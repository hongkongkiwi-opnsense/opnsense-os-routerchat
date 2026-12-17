use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::watch;

use routerchatd::config::Config;
use routerchatd::http::AppState;
use routerchatd::opnsense::{OpnsenseApi, OpnsenseClient};
use routerchatd::providers::install_rustls_provider;
use routerchatd::security::token::{TokenSigner, SCOPE_ASK, SCOPE_CONFIGURE};
use routerchatd::store::{SecretBox, Store};

#[derive(Parser, Debug)]
#[command(
    name = "routerchatd",
    version,
    about = "RouterChat daemon for the OPNsense os-routerchat plugin"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run the HTTP/SSE daemon in the foreground (used by rc.d/daemon(8)).
    Serve {
        #[arg(long, default_value = "/usr/local/etc/routerchat/config.toml")]
        config: PathBuf,
    },
    /// Mint a scoped session token locally (development tooling).
    MintToken {
        #[arg(long, default_value = "/usr/local/etc/routerchat/config.toml")]
        config: PathBuf,
        #[arg(long)]
        user: String,
        #[arg(long, default_value = "ask")]
        scopes: String,
        #[arg(long)]
        ttl_secs: Option<u64>,
    },
    /// Validate a config file and report effective socket/listener settings.
    CheckConfig {
        #[arg(long, default_value = "/usr/local/etc/routerchat/config.toml")]
        config: PathBuf,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    install_rustls_provider();
    let cli = Cli::parse();
    match cli.command {
        Commands::Serve { config } => run_serve(&config).await,
        Commands::MintToken {
            config,
            user,
            scopes,
            ttl_secs,
        } => run_mint_token(&config, &user, &scopes, ttl_secs).await,
        Commands::CheckConfig { config } => run_check_config(&config),
    }
}

fn run_check_config(path: &Path) -> anyhow::Result<()> {
    let cfg = Config::load(path)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "data_dir": cfg.server.data_dir,
            "db_path": cfg.db_path(),
            "public_socket": cfg.server.public_socket,
            "internal_socket": cfg.server.internal_socket,
            "listen": cfg.server.listen,
            "internal_listen": cfg.server.internal_listen,
            "web_dir": cfg.server.web_dir,
            "opnsense_url": cfg.opnsense.url,
            "opnsense_credentials_configured": cfg.secrets_vault_configured(),
            "token_ttl_secs": cfg.server.token_ttl_secs,
            "auto_revert_secs": cfg.limits.auto_revert_secs
        }))?
    );
    Ok(())
}

async fn run_mint_token(
    config_path: &Path,
    user: &str,
    scopes_csv: &str,
    ttl_secs: Option<u64>,
) -> anyhow::Result<()> {
    let cfg = Config::load(config_path)?;
    std::fs::create_dir_all(&cfg.server.data_dir)
        .with_context(|| format!("create {}", cfg.server.data_dir.display()))?;
    let (signer, _) = TokenSigner::load_or_create(&cfg.token_key_path(), cfg.server.token_ttl_secs)?;
    let scopes: Vec<String> = scopes_csv
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if scopes.is_empty() {
        anyhow::bail!("no scopes supplied");
    }
    for scope in &scopes {
        if scope != SCOPE_ASK && scope != SCOPE_CONFIGURE {
            anyhow::bail!("unknown scope '{scope}'");
        }
    }
    let ttl = ttl_secs.unwrap_or(signer.ttl_secs()).clamp(60, 86_400);
    let token = signer.mint_with_ttl(user, scopes.clone(), ttl)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "token": token,
            "user": user,
            "scopes": scopes,
            "ttl_secs": ttl
        }))?
    );
    Ok(())
}

async fn run_serve(config_path: &Path) -> anyhow::Result<()> {
    let cfg = Config::load(config_path)?;
    init_tracing(cfg.server.log_file.as_deref(), cfg.server.log_max_bytes)?;
    std::fs::create_dir_all(&cfg.server.data_dir)
        .with_context(|| format!("create data dir {}", cfg.server.data_dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&cfg.server.data_dir, std::fs::Permissions::from_mode(0o700));
    }

    let (secrets, secrets_created) = SecretBox::load_or_create(&cfg.master_key_path())?;
    let (signer, token_created) =
        TokenSigner::load_or_create(&cfg.token_key_path(), cfg.server.token_ttl_secs)?;
    if secrets_created || token_created {
        tracing::info!("initialized RouterChat local encryption/token keys");
    }
    let store = Store::open(&cfg.db_path()).await?;
    let opnsense = OpnsenseClient::from_config(&cfg.opnsense)?;
    let api: Arc<dyn OpnsenseApi> = Arc::new(opnsense);
    let state = AppState::new(cfg.clone(), store, signer, secrets, api).await?;

    // Periodic storage retention (active plans/conversations protected).
    {
        let maintenance_store = state.store.clone();
        tokio::spawn(async move {
            loop {
                match routerchatd::retention::run(&maintenance_store).await {
                    Ok(report) if report.total_deleted() > 0 => {
                        tracing::info!(
                            deleted = report.total_deleted(),
                            "storage retention pruned old rows"
                        );
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "storage retention failed"),
                }
                tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
            }
        });
    }

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        data_dir = %cfg.server.data_dir.display(),
        opnsense_configured = cfg.secrets_vault_configured(),
        "RouterChat daemon starting"
    );

    let public_router = state.build_public_router();
    let internal_router = state.build_internal_router();
    let (shutdown_tx, _) = watch::channel(false);

    let public_cfg = cfg.clone();
    let internal_cfg = cfg.clone();
    let public_rx = shutdown_tx.subscribe();
    let internal_rx = shutdown_tx.subscribe();

    let mut public_task = tokio::spawn(async move {
        serve_public(public_cfg, public_router, wait_for_shutdown(public_rx)).await
    });
    let mut internal_task = tokio::spawn(async move {
        serve_internal(internal_cfg, internal_router, wait_for_shutdown(internal_rx)).await
    });

    let mut error: Option<anyhow::Error> = None;
    tokio::select! {
        _ = shutdown_signal() => {
            tracing::info!("shutdown signal received");
        }
        res = &mut public_task => {
            match res {
                Ok(Ok(())) => tracing::warn!("public listener exited unexpectedly"),
                Ok(Err(e)) => error = Some(e),
                Err(e) => error = Some(anyhow::anyhow!("public listener task failed: {e}")),
            }
        }
        res = &mut internal_task => {
            match res {
                Ok(Ok(())) => tracing::warn!("internal listener exited unexpectedly"),
                Ok(Err(e)) => error = Some(e),
                Err(e) => error = Some(anyhow::anyhow!("internal listener task failed: {e}")),
            }
        }
    }
    let _ = shutdown_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        let _ = public_task.await;
        let _ = internal_task.await;
    })
    .await;
    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

async fn wait_for_shutdown(mut rx: watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

async fn serve_public(
    cfg: Config,
    router: axum::Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    if let Some(addr) = cfg.server.listen.as_deref() {
        let listener = TcpListener::bind(addr)
            .await
            .with_context(|| format!("bind public listener {addr}"))?;
        tracing::info!(%addr, "public API listening (dev TCP; token auth required)");
        axum::serve(listener, router)
            .with_graceful_shutdown(shutdown)
            .await
            .context("public TCP server")?;
        return Ok(());
    }
    let path = cfg.server.public_socket.clone();
    prepare_socket_path(&path)?;
    let listener = UnixListener::bind(&path)
        .with_context(|| format!("bind public socket {}", path.display()))?;
    set_socket_mode(&path, 0o666)?;
    tracing::info!(socket = %path.display(), "public API listening (unix socket; token auth required)");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await
        .context("public unix server")?;
    let _ = std::fs::remove_file(&path);
    Ok(())
}

async fn serve_internal(
    cfg: Config,
    router: axum::Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    if let Some(addr) = cfg.server.internal_listen.as_deref() {
        let listener = TcpListener::bind(addr)
            .await
            .with_context(|| format!("bind internal listener {addr}"))?;
        tracing::info!(%addr, "internal token-mint API listening (dev TCP)");
        axum::serve(listener, router)
            .with_graceful_shutdown(shutdown)
            .await
            .context("internal TCP server")?;
        return Ok(());
    }
    let path = cfg.server.internal_socket.clone();
    prepare_socket_path(&path)?;
    let listener = UnixListener::bind(&path)
        .with_context(|| format!("bind internal socket {}", path.display()))?;
    set_socket_mode(&path, 0o600)?;
    tracing::info!(socket = %path.display(), "internal token-mint API listening (unix socket, 0600)");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await
        .context("internal unix server")?;
    let _ = std::fs::remove_file(&path);
    Ok(())
}

fn prepare_socket_path(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::FileTypeExt as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create socket directory {}", parent.display()))?;
    }
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_socket() {
                std::fs::remove_file(path)
                    .with_context(|| format!("remove stale socket {}", path.display()))?;
            } else {
                anyhow::bail!(
                    "refusing to replace existing non-socket path {}",
                    path.display()
                );
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(anyhow::anyhow!("cannot inspect {}: {e}", path.display()));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_socket_mode(path: &Path, mode: u32) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| format!("chmod socket {}", path.display()))
}

#[cfg(not(unix))]
fn set_socket_mode(_path: &Path, _mode: u32) -> anyhow::Result<()> {
    Ok(())
}

#[derive(Clone)]
struct FileWriter(Arc<Mutex<std::fs::File>>);

impl std::io::Write for FileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        std::io::Write::write(&mut *self.0.lock().unwrap(), buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut *self.0.lock().unwrap())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for FileWriter {
    type Writer = FileWriter;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn init_tracing(log_file: Option<&Path>, max_bytes: u64) -> anyhow::Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    if let Some(path) = log_file {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        // Keep logs bounded on small router filesystems: rotate once at size.
        if let Ok(meta) = std::fs::metadata(path) {
            if max_bytes > 0 && meta.len() >= max_bytes {
                let rotated = path.with_extension("log.1");
                let _ = std::fs::remove_file(&rotated);
                let _ = std::fs::rename(path, rotated);
            }
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("open log file {}", path.display()))?;
        let writer = FileWriter(Arc::new(Mutex::new(file)));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(writer)
            .try_init();
    } else {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .try_init();
    }
    Ok(())
}
