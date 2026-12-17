export interface Conversation {
  id: string;
  title: string;
  mode: 'ask' | 'configure' | string;
  model: string | null;
  created_at: string;
  updated_at: string;
}

export interface MessagePart {
  type: string;
  [key: string]: unknown;
}

export interface MessageView {
  id: string;
  role: 'user' | 'assistant' | string;
  content: string;
  parts: MessagePart[];
  created_at: string;
  pending?: boolean;
}

export interface PlanStepView {
  id: string;
  plan_id: string;
  seq: number;
  tool_name: string;
  title: string;
  args: Record<string, unknown>;
  risk: string;
  status: string;
  preview: Record<string, unknown> | null;
  result: Record<string, unknown> | null;
  error: string | null;
  started_at: string | null;
  finished_at: string | null;
}

export interface SecretRequirement {
  key: string;
  label: string;
}

export interface PlanView {
  id: string;
  conversation_id: string;
  title: string;
  summary: string;
  status: string;
  risk: string;
  hash: string;
  snapshot_id: string | null;
  created_at: string;
  updated_at: string;
  approved_by: string | null;
  approved_at: string | null;
  auto_revert_at: number | null;
  steps: PlanStepView[];
  required_secrets: SecretRequirement[];
}

export interface ArtifactView {
  id: string;
  conversation_id?: string | null;
  message_id?: string | null;
  kind: string;
  title: string;
  spec: Record<string, unknown>;
  created_at: string;
}

export interface ToolCallView {
  id: string;
  turn_id?: string | null;
  tool_name: string;
  kind: string;
  args: Record<string, unknown>;
  result: unknown;
  status: string;
  risk: string;
  created_at: string;
}

export interface LiveTool {
  call_id: string;
  tool_name: string;
  args: Record<string, unknown>;
  status: 'running' | 'ok' | 'error' | 'proposed';
  result?: unknown;
  started_at: string;
}

export interface AttachmentMeta {
  id: string;
  conversation_id: string;
  message_id?: string | null;
  filename: string;
  mime: string;
  kind: string;
  size: number;
  created_at: string;
}

export interface ConversationDetail {
  conversation: Conversation;
  messages: MessageView[];
  plans: PlanView[];
  artifacts: ArtifactView[];
  attachments?: AttachmentMeta[];
  tool_calls: ToolCallView[];
}

export interface ProviderView {
  id: string;
  name: string;
  transport: string;
  adapter: string | null;
  base_url: string | null;
  auth_type: string;
  has_secret: boolean;
  enabled: boolean;
  config: Record<string, unknown>;
  created_at: string;
  updated_at: string;
}

export interface ProviderTemplate {
  adapter: string;
  name: string;
  base_url: string | null;
  auth: string;
  default_model: string;
}

export interface CatalogModel {
  provider: string;
  provider_name: string;
  id: string;
  name: string;
  context?: number;
  output?: number;
  tool_call: boolean;
  attachment: boolean;
  reasoning: boolean;
  cost_input?: number;
  cost_output?: number;
}

export interface RouterNote {
  id: string;
  content: string;
  updated_at: string;
}

export interface SettingEntry {
  key: string;
  value: unknown;
}

export interface SettingsResponse {
  settings: SettingEntry[];
  notes: RouterNote[];
  version: string;
}

export interface AuditRow {
  id: string;
  ts: string;
  actor: string;
  action: string;
  tool_name: string | null;
  plan_id: string | null;
  args_hash: string | null;
  result_summary: string | null;
  metadata: Record<string, unknown>;
}

export interface OAuthConnectorInfo {
  id: string;
  display_name: string;
  flow: string;
  implemented: boolean;
  notes: string;
}
