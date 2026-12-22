use super::{Auth, Def, Preset, SecretExt};

const ANTHROPIC_MODELS: Option<[&str; 3]> =
    Some(["claude-haiku-5-5", "claude-sonnet-5-5", "claude-opus-5-5"]);

const fn def(
    auth: Auth,
    required: &'static [&'static str],
    secret_ext: SecretExt,
    hint: &'static str,
    catalog: bool,
    default_models: Option<[&'static str; 3]>,
) -> Def {
    Def {
        auth,
        required,
        secret_ext,
        hint,
        catalog,
        default_models,
    }
}

impl Preset {
    #[must_use]
    pub fn def(self) -> Def {
        use Auth::{Ambient, File, Inline};
        use SecretExt::{Json, Key};
        match self {
            Self::Anthropic => def(File, &[], Key, "Anthropic API key", true, ANTHROPIC_MODELS),
            Self::Openai => def(
                File,
                &[],
                Key,
                "OpenAI API key; serves Chat Completions and Responses (Codex CLI); set `modelByTier`",
                true,
                None,
            ),
            Self::Gemini => def(
                File,
                &[],
                Key,
                "Gemini API key; serves Gemini, Chat Completions and Messages calls; set `modelByTier`",
                true,
                None,
            ),
            Self::Greenpt => def(
                File,
                &[],
                Key,
                "GreenPT API key",
                true,
                Some(["glm-5.3-flash", "glm-5.3", "kimi-k3"]),
            ),
            Self::Mistral => def(
                File,
                &[],
                Key,
                "Mistral API key (Studio or Vibe key; draws the plan allowance, then pay-as-you-go). \
                 Reasoning models (mistral-large, magistral) are not supported by the gateway yet",
                true,
                Some([
                    "mistral-small-latest",
                    "codestral-latest",
                    "mistral-vibe-cli-latest",
                ]),
            ),
            Self::Bedrock => def(
                File,
                &["awsRegion"],
                Key,
                "Bedrock API key; model IDs like us.anthropic.claude-sonnet-5-5-v1:0",
                false,
                None,
            ),
            Self::Vertex => def(
                File,
                &["vertexProject", "vertexRegion"],
                Json,
                "GCP service-account JSON; model IDs like claude-sonnet-5-5@20260101",
                false,
                None,
            ),
            Self::Foundry => def(
                File,
                &["azureResource"],
                Key,
                "Azure AI Foundry API key (Anthropic models)",
                false,
                ANTHROPIC_MODELS,
            ),
            Self::AnthropicCompatible => def(
                File,
                &["baseUrl"],
                Key,
                "API key of the Messages endpoint (e.g. an upstream agentgateway consumer key)",
                false,
                None,
            ),
            Self::OpenaiCompatible => def(
                File,
                &["baseUrl"],
                Key,
                "API key of the Chat Completions endpoint (vLLM, GreenPT-like hosts)",
                false,
                None,
            ),
            Self::BedrockIam => def(
                Inline,
                &["awsRegion"],
                Json,
                "AWS IAM key pair as JSON {\"accessKeyId\":\"...\",\"secretAccessKey\":\"...\",\"sessionToken\":\"...\"} \
                 (sessionToken optional); stored inline in the gateway config.yaml \
                 (0600, agentgateway v1.7.0 has no file reference); prefer `bedrock` (API key file)",
                false,
                None,
            ),
            Self::FoundryEntra => def(
                Inline,
                &["azureResource", "azureTenant", "azureClient"],
                Key,
                "Entra app client secret (Anthropic models on Foundry); stored inline in the gateway config.yaml \
                 (0600, agentgateway v1.7.0 has no file reference); prefer `foundry` (API key file)",
                false,
                ANTHROPIC_MODELS,
            ),
            Self::BedrockAmbient => def(
                Ambient,
                &["awsRegion"],
                Key,
                concat!(
                    "none; uses the gateway instance role, shared by the whole gateway ",
                    "(single-Workspace instances only)"
                ),
                false,
                None,
            ),
            Self::VertexAmbient => def(
                Ambient,
                &["vertexProject", "vertexRegion"],
                Key,
                concat!(
                    "none; uses the gateway application-default credentials, shared by the whole gateway ",
                    "(single-Workspace instances only)"
                ),
                false,
                None,
            ),
            Self::FoundryAmbient => def(
                Ambient,
                &["azureResource"],
                Key,
                concat!(
                    "none; uses the gateway managed identity, shared by the whole gateway ",
                    "(single-Workspace instances only)"
                ),
                false,
                ANTHROPIC_MODELS,
            ),
        }
    }
}
