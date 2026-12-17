pub mod handlers;

use std::sync::Arc;

use crate::agent::AgentService;
use crate::audio::AudioService;
use crate::config::Config;
use crate::error::AppResult;
use crate::events::EventHub;
use crate::mcp::{McpApi, McpService};
use crate::memory::{MemoryApi, MemoryService};
use crate::opnsense::OpnsenseApi;
use crate::plan::PlanEngine;
use crate::providers::catalog::CatalogService;
use crate::providers::{LlmBackend, ProviderService};
use crate::security::TokenSigner;
use crate::store::{SecretBox, Store};
use crate::tools::ToolRegistry;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub store: Store,
    pub signer: TokenSigner,
    pub secrets: SecretBox,
    pub api: Arc<dyn OpnsenseApi>,
    pub tools: Arc<ToolRegistry>,
    pub events: Arc<EventHub>,
    pub plans: PlanEngine,
    pub providers: ProviderService,
    pub catalog: CatalogService,
    pub mcp: Arc<McpService>,
    pub memory: Arc<MemoryService>,
    pub audio: Arc<AudioService>,
    pub agent: Arc<AgentService>,
}

impl AppState {
    pub async fn new(
        config: Config,
        store: Store,
        signer: TokenSigner,
        secrets: SecretBox,
        api: Arc<dyn OpnsenseApi>,
    ) -> anyhow::Result<Self> {
        let events = Arc::new(EventHub::new());
        let tools = Arc::new(ToolRegistry::builtin());
        let providers = ProviderService::new(store.clone(), secrets.clone(), &config.network)?;
        let catalog = CatalogService::new(&config.server.data_dir, &config.network)
            .map_err(|e| anyhow::anyhow!("catalog service: {e}"))?;
        let mcp = Arc::new(McpService::new(
            store.clone(),
            secrets.clone(),
            config.network.clone(),
        ));
        let mcp_api: Arc<dyn McpApi> = mcp.clone();
        let memory = Arc::new(MemoryService::new(
            store.clone(),
            secrets.clone(),
            config.network.clone(),
        ));
        let memory_api: Arc<dyn MemoryApi> = memory.clone();
        let audio = Arc::new(AudioService::new(
            store.clone(),
            secrets.clone(),
            config.network.clone(),
        ));
        let plans = PlanEngine::new(
            store.clone(),
            api.clone(),
            tools.clone(),
            events.clone(),
            secrets.clone(),
            config.limits.clone(),
        )
        .with_mcp(mcp_api.clone());
        let agent = AgentService::new(
            store.clone(),
            api.clone(),
            tools.clone(),
            plans.clone(),
            events.clone(),
            Arc::new(providers.clone()) as Arc<dyn LlmBackend>,
            config.limits.clone(),
            secrets.clone(),
            config.network.clone(),
            Some(mcp_api),
            Some(memory_api),
        );
        Ok(Self {
            config: Arc::new(config),
            store,
            signer,
            secrets,
            api,
            tools,
            events,
            plans,
            providers,
            catalog,
            mcp,
            memory,
            audio,
            agent: Arc::new(agent),
        })
    }

    pub fn build_public_router(&self) -> axum::Router {
        handlers::public_router(self.clone())
    }

    pub fn build_internal_router(&self) -> axum::Router {
        handlers::internal_router(self.clone())
    }
}

pub fn require_scope(claims: &crate::security::Claims, scope: &str) -> AppResult<()> {
    if claims.has_scope(scope) {
        Ok(())
    } else {
        Err(crate::error::AppError::forbidden(format!(
            "token lacks required scope '{scope}'"
        )))
    }
}
