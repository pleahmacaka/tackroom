use super::{Harness, Login, claude, codex, gemini, goose, opencode};
use crate::Api::{Anthropic, Gemini, OpenAi, OpenAiResponses};
use crate::ConfigFormat::{Json, Jsonc, Toml};
use crate::{Endpoint, Install, Route};

// macOS keeps Claude Code credentials in the Keychain, not in this file
const CLAUDE_LOGIN: Login = if cfg!(target_os = "macos") {
    Login::Hint(".credentials.json")
} else {
    Login::File(".credentials.json")
};

const ANTIGRAVITY: &str = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app";

pub static HARNESSES: &[Harness] = &[
    Harness::npm("claude-code", &["claude"], "@anthropic-ai/claude-code")
        .adapter(
            "claude-agent-acp",
            "claude-acp",
            Some("CLAUDE_CODE_EXECUTABLE"),
        )
        .state_home(".claude")
        .config(&[("settings.json", Json)])
        .login(CLAUDE_LOGIN)
        .account(claude::account)
        .usage(claude::usage)
        .skills(".claude/skills")
        .routes(&[Route::new(Anthropic, claude_code)])
        .state_var("CLAUDE_CONFIG_DIR"),
    Harness::npm("codex", &["codex"], "@openai/codex")
        .adapter("codex-acp", "codex-acp", Some("CODEX_PATH"))
        .state_home(".codex")
        .config(&[("config.toml", Toml)])
        .login(Login::File("auth.json"))
        .usage(codex::usage)
        .account(codex::account)
        .skills(".agents/skills")
        .routes(&[Route::new(OpenAiResponses, codex::endpoint)])
        .state_var("CODEX_HOME"),
    Harness::npm("pi", &["pi"], "@earendil-works/pi-coding-agent")
        .adapter("pi-acp", "pi-acp", Some("PI_ACP_PI_COMMAND"))
        .state_home(".pi/agent")
        .config(&[("settings.json", Json)])
        .login(Login::File("auth.json"))
        .state_var("PI_CODING_AGENT_DIR"),
    Harness::npm("opencode", &["opencode"], "@opencode/cli")
        .acp(&["acp"])
        .state_dir(opencode::state_dir)
        .config_dir(opencode::config_dir)
        .config(&[("opencode.json", Jsonc), ("opencode.jsonc", Jsonc)])
        .xdg_state()
        .login(Login::File("auth.json"))
        .usage(opencode::usage)
        .routes(&[
            Route::new(OpenAi, |e, i| {
                opencode_config(i, "@ai-sdk/openai-compatible", e.base_url.clone(), e)
            }),
            Route::new(OpenAiResponses, |e, i| {
                opencode_config(i, "@ai-sdk/openai", e.base_url.clone(), e)
            }),
            Route::new(Anthropic, |e, i| {
                opencode_config(i, "@ai-sdk/anthropic", e.url("v1"), e)
            }),
            Route::new(Gemini, |e, i| {
                opencode_config(i, "@ai-sdk/google", e.url("v1beta"), e)
            }),
        ]),
    Harness::registry("goose", &["goose"], "goose")
        .acp(&["acp"])
        .state_dir(goose::state_dir)
        .login(Login::Hint("secrets.yaml"))
        .routes(&[
            Route::new(OpenAi, |e, i| {
                goose(e, i, "openai", "OPENAI_BASE_URL", "OPENAI_API_KEY")
            }),
            Route::new(Anthropic, |e, i| {
                goose(e, i, "anthropic", "ANTHROPIC_HOST", "ANTHROPIC_API_KEY")
            }),
            Route::new(Gemini, |e, i| {
                goose(e, i, "google", "GOOGLE_HOST", "GOOGLE_API_KEY")
            }),
        ])
        .state_var("GOOSE_PATH_ROOT"),
    Harness::npm("omp", &["omp"], "@oh-my-pi/pi-coding-agent")
        .acp(&["acp"])
        .state_home(".omp/agent")
        .routes(&[
            Route::new(OpenAi, |e, i| {
                i.set("LITELLM_BASE_URL", &e.base_url);
                i.set("LITELLM_API_KEY", &e.api_key);
                i.arg("--model", format!("litellm/{}", e.model));
            }),
            Route::new(Anthropic, |e, i| {
                i.set("ANTHROPIC_BASE_URL", &e.base_url);
                i.set("ANTHROPIC_API_KEY", &e.api_key);
                i.arg("--model", format!("anthropic/{}", e.model));
            }),
        ])
        .state_var("PI_CODING_AGENT_DIR"),
    Harness::npm("gemini", &["gemini"], "@google/gemini-cli")
        .acp(&["--acp"])
        .state_home(".gemini")
        .config(&[("settings.json", Json)])
        .account(gemini::account)
        .home_var("GEMINI_CLI_HOME")
        .routes(&[Route::new(Gemini, |e, i| {
            i.set("GOOGLE_GEMINI_BASE_URL", &e.base_url);
            i.set("GEMINI_API_KEY", &e.api_key);
            i.set("GEMINI_MODEL", &e.model);
        })]),
    Harness::npm("copilot", &["copilot"], "@github/copilot")
        .acp(&["--acp"])
        .state_home(".copilot")
        .config(&[("settings.json", Jsonc)])
        .routes(&[
            Route::new(OpenAi, |e, i| copilot(e, i, "openai", Some("completions"))),
            Route::new(OpenAiResponses, |e, i| {
                copilot(e, i, "openai", Some("responses"))
            }),
            Route::new(Anthropic, |e, i| copilot(e, i, "anthropic", None)),
        ]),
    Harness::registry("cursor", &["cursor-agent"], "cursor")
        .acp(&["acp"])
        .state_home(".cursor")
        .config(&[("cli-config.json", Json)]),
    Harness::manifest("antigravity", &["agy"], ANTIGRAVITY, "antigravity")
        .acp(&["acp"])
        .state_home(".gemini/antigravity-cli")
        .skills(".agents/skills"),
    Harness::npm("qwen", &["qwen"], "@qwen-code/qwen-code")
        .acp(&["--acp"])
        .state_home(".qwen")
        .config(&[("settings.json", Json)])
        .routes(&[
            Route::new(OpenAi, |e, i| qwen(e, i, "openai", "OPENAI")),
            Route::new(OpenAiResponses, |e, i| {
                qwen(e, i, "openai-responses", "OPENAI")
            }),
            Route::new(Anthropic, |e, i| qwen(e, i, "anthropic", "ANTHROPIC")),
        ])
        .state_var("QWEN_HOME"),
    Harness::npm("kimi", &["kimi"], "@moonshot-ai/kimi-code")
        .state_var("KIMI_CODE_HOME")
        .acp(&["acp"])
        .state_home(".kimi-code")
        .routes(&[
            Route::new(OpenAi, |e, i| kimi(e, i, "openai")),
            Route::new(Anthropic, |e, i| kimi(e, i, "anthropic")),
        ]),
    Harness::npm("droid", &["droid"], "droid")
        .acp(&["exec", "--output-format", "acp-daemon"])
        .state_home(".factory")
        .config(&[("settings.json", Json)]),
    Harness::npm("auggie", &["auggie"], "@augmentcode/auggie")
        .acp(&["--acp"])
        .state_home(".augment"),
    Harness::npm("cline", &["cline"], "cline")
        .acp(&["--acp"])
        .state_home(".cline")
        .state_var("CLINE_DIR"),
    Harness::npm(
        "codebuddy",
        &["codebuddy", "cbc"],
        "@tencent-ai/codebuddy-code",
    )
    .acp(&["--acp"])
    .state_home(".codebuddy")
    .state_var("CODEBUDDY_CONFIG_DIR")
    .routes(&[Route::new(OpenAi, |e, i| {
        i.set("CODEBUDDY_BASE_URL", &e.base_url);
        i.set("CODEBUDDY_API_KEY", &e.api_key);
        i.set("CODEBUDDY_MODEL", &e.model);
    })]),
    Harness::npm("grok", &["grok"], "@xai-official/grok")
        .acp(&["agent", "stdio"])
        .state_home(".grok")
        .state_var("GROK_HOME")
        .routes(&[Route::new(OpenAi, |e, i| {
            i.set("GROK_MODELS_BASE_URL", &e.base_url);
            i.set("XAI_API_KEY", &e.api_key);
            i.set("GROK_DEFAULT_MODEL", &e.model);
        })]),
    Harness::uv("openhands", &["openhands"], "openhands")
        .acp(&["acp"])
        .state_home(".openhands")
        .state_var("OPENHANDS_PERSISTENCE_DIR"),
    Harness::npm("kilo", &["kilo", "kilocode"], "@kilocode/cli")
        .xdg_state()
        .acp(&["acp"])
        .routes(&[
            Route::new(OpenAi, |e, i| {
                kilo_config(i, "@ai-sdk/openai-compatible", e.base_url.clone(), e)
            }),
            Route::new(OpenAiResponses, |e, i| {
                kilo_config(i, "@ai-sdk/openai", e.base_url.clone(), e)
            }),
            Route::new(Anthropic, |e, i| {
                kilo_config(i, "@ai-sdk/anthropic", e.url("v1"), e)
            }),
        ]),
    Harness::registry("devin", &["devin"], "devin").acp(&["acp"]),
    Harness::registry("kiro", &["kiro-cli"], "kiro").acp(&["acp"]),
    Harness::registry("junie", &["junie"], "junie").acp(&["--acp=true"]),
    Harness::npm("qoder", &["qodercli", "qoder"], "@qoder-ai/qodercli").acp(&["--acp"]),
    Harness::registry("poolside", &["pool"], "poolside")
        .acp(&["acp"])
        .routes(&[Route::new(OpenAi, |e, i| {
            i.set("POOLSIDE_STANDALONE_BASE_URL", &e.base_url);
            i.set("POOLSIDE_API_KEY", &e.api_key);
            i.set("POOLSIDE_STANDALONE_MODEL", &e.model);
        })]),
    Harness::registry("cortex", &["cortex"], "cortex-code").acp(&["acp", "serve"]),
    Harness::npm("bob", &["bob"], "@ibm/bob").acp(&["acp"]),
    Harness::registry("autohand", &["autohand"], "autohand")
        .acp(&["--acp"])
        .routes(&[
            Route::new(OpenAi, |e, i| autohand(e, i, "openai")),
            Route::new(Anthropic, |e, i| autohand(e, i, "anthropic")),
        ]),
    Harness::npm("dimcode", &["dimcode"], "dimcode").acp(&["acp"]),
    Harness::npm("dirac", &["dirac"], "dirac-cli")
        .acp(&["--acp"])
        .routes(&[
            Route::new(OpenAi, |e, i| dirac(e, i, "openai")),
            Route::new(Anthropic, |e, i| dirac(e, i, "anthropic")),
            Route::new(Gemini, |e, i| dirac(e, i, "gemini")),
        ]),
    Harness::npm("nova", &["nova"], "@compass-ai/nova").acp(&["acp"]),
    Harness::registry("kimchi", &["kimchi"], "kimchi").acp(&["--mode", "acp"]),
    Harness::registry("crow-cli", &["crow-cli"], "crow-cli").acp(&["acp"]),
    Harness::registry("stakpak", &["stakpak"], "stakpak").acp(&["acp"]),
    Harness::npm("minimax", &["mcode"], "@minimax-ai/code").acp(&["acp"]),
    Harness::npm("glm", &["glm-acp-agent"], "glm-acp-agent")
        .acp(&[])
        .routes(&[Route::new(OpenAi, |e, i| {
            i.set("ACP_GLM_BASE_URL", &e.base_url);
            i.set("Z_AI_API_KEY", &e.api_key);
            i.set("ACP_GLM_MODEL", &e.model);
            i.set("ACP_GLM_AVAILABLE_MODELS", &e.model);
        })]),
    Harness::npm("deepagents", &["deepagents-acp"], "deepagents-acp")
        .acp(&[])
        .routes(&[
            Route::new(OpenAi, |e, i| {
                i.set("OPENAI_API_BASE", &e.base_url);
                i.set("OPENAI_API_KEY", &e.api_key);
                i.arg("--model", format!("openai:{}", e.model));
            }),
            Route::new(Anthropic, |e, i| {
                i.set("ANTHROPIC_API_URL", &e.base_url);
                i.set("ANTHROPIC_API_KEY", &e.api_key);
                i.arg("--model", format!("anthropic:{}", e.model));
            }),
        ]),
    Harness::uv("fast-agent", &["fast-agent-acp"], "fast-agent-acp")
        .acp(&["-x"])
        .routes(&[
            Route::new(OpenAi, |e, i| fast_agent(e, i, "generic", "GENERIC")),
            Route::new(OpenAiResponses, |e, i| {
                fast_agent(e, i, "openresponses", "OPENRESPONSES")
            }),
            Route::new(Anthropic, |e, i| fast_agent(e, i, "anthropic", "ANTHROPIC")),
        ]),
    Harness::registry("vtcode", &["vtcode"], "vtcode")
        .acp_env(&["acp"], &[("VT_ACP_ENABLED", "1")])
        .routes(&[
            Route::new(OpenAi, |e, i| {
                vtcode(e, i, "openai", "OPENAI", e.base_url.clone())
            }),
            Route::new(Anthropic, |e, i| {
                vtcode(e, i, "anthropic", "ANTHROPIC", e.url("v1"))
            }),
            Route::new(Gemini, |e, i| {
                vtcode(e, i, "gemini", "GEMINI", e.url("v1beta"))
            }),
        ]),
    Harness::registry("muse", &["muse"], "muse-code")
        .acp_env(&["acp"], &[("MUSE_EXPERIMENTAL_ACP", "on")]),
    Harness::npm("amp", &["amp"], "@sourcegraph/amp").adapter("amp-acp", "amp-acp", None),
    Harness::uv("vibe", &["vibe"], "mistral-vibe")
        .adapter("vibe-acp", "mistral-vibe", None)
        .state_home(".vibe")
        .state_var("VIBE_HOME")
        .config(&[("config.toml", Toml)]),
    Harness::npm("letta", &["letta"], "@letta-ai/letta-code").adapter(
        "letta-acp",
        "letta-acp",
        None,
    ),
    Harness::uv("aider", &["aider"], "aider-chat").routes(&[
        Route::new(OpenAi, |e, i| {
            i.set("OPENAI_API_BASE", &e.base_url);
            i.set("OPENAI_BASE_URL", &e.base_url);
            i.set("OPENAI_API_KEY", &e.api_key);
            i.set("AIDER_MODEL", format!("openai/{}", e.model));
        }),
        Route::new(Anthropic, |e, i| {
            i.set("ANTHROPIC_API_BASE", &e.base_url);
            i.set("ANTHROPIC_API_KEY", &e.api_key);
            i.set("AIDER_MODEL", format!("anthropic/{}", e.model));
        }),
    ]),
    Harness::npm("crush", &["crush"], "@charmland/crush"),
];

fn claude_code(e: &Endpoint, i: &mut Install) {
    i.set("ANTHROPIC_BASE_URL", &e.base_url);
    i.set("ANTHROPIC_AUTH_TOKEN", &e.api_key);
    i.set("ANTHROPIC_API_KEY", "");

    for var in [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    ] {
        i.set(var, &e.model);
    }
}

fn opencode_config(i: &mut Install, package: &str, base_url: String, e: &Endpoint) {
    opencode::set_config(i, "OPENCODE_CONFIG_CONTENT", package, base_url, e);
}

fn kilo_config(i: &mut Install, package: &str, base_url: String, e: &Endpoint) {
    opencode::set_config(i, "KILO_CONFIG_CONTENT", package, base_url, e);
}

fn goose(e: &Endpoint, i: &mut Install, provider: &str, url_var: &str, key_var: &str) {
    i.set("GOOSE_PROVIDER", provider);
    i.set(url_var, &e.base_url);
    i.set(key_var, &e.api_key);
    i.set("GOOSE_MODEL", &e.model);
}

fn copilot(e: &Endpoint, i: &mut Install, provider: &str, wire_api: Option<&str>) {
    i.set("COPILOT_PROVIDER_TYPE", provider);
    i.set("COPILOT_PROVIDER_BASE_URL", &e.base_url);
    i.set("COPILOT_PROVIDER_API_KEY", &e.api_key);
    i.set("COPILOT_MODEL", &e.model);

    if let Some(wire_api) = wire_api {
        i.set("COPILOT_PROVIDER_WIRE_API", wire_api);
    }
}

fn qwen(e: &Endpoint, i: &mut Install, auth_type: &str, prefix: &str) {
    i.arg("--auth-type", auth_type);
    i.set(&format!("{prefix}_BASE_URL"), &e.base_url);
    i.set(&format!("{prefix}_API_KEY"), &e.api_key);
    i.set(&format!("{prefix}_MODEL"), &e.model);
}

fn kimi(e: &Endpoint, i: &mut Install, provider: &str) {
    i.set("KIMI_MODEL_PROVIDER_TYPE", provider);
    i.set("KIMI_MODEL_BASE_URL", &e.base_url);
    i.set("KIMI_MODEL_API_KEY", &e.api_key);
    i.set("KIMI_MODEL_NAME", &e.model);
}

fn autohand(e: &Endpoint, i: &mut Install, provider: &str) {
    i.arg("--set", format!("provider={provider}"));
    i.arg("--set", format!("{provider}.baseUrl={}", e.base_url));
    i.arg("--set", format!("{provider}.apiKey={}", e.api_key));
    i.arg("--set", format!("{provider}.model={}", e.model));
}

fn dirac(e: &Endpoint, i: &mut Install, provider: &str) {
    i.set("DIRAC_PROVIDER", provider);
    i.set("DIRAC_BASE_URL", &e.base_url);
    i.set("DIRAC_API_KEY", &e.api_key);
    i.set("DIRAC_MODEL", &e.model);
}

fn fast_agent(e: &Endpoint, i: &mut Install, provider: &str, prefix: &str) {
    i.set(&format!("{prefix}_BASE_URL"), &e.base_url);
    i.set(&format!("{prefix}_API_KEY"), &e.api_key);
    i.set("FAST_AGENT_MODEL", format!("{provider}.{}", e.model));
}

fn vtcode(e: &Endpoint, i: &mut Install, provider: &str, prefix: &str, base_url: String) {
    i.arg("--provider", provider);
    i.arg("--model", &e.model);
    i.set(&format!("{prefix}_BASE_URL"), base_url);
    i.set(&format!("{prefix}_API_KEY"), &e.api_key);
}
