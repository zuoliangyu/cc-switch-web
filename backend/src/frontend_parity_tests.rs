//! Constants the frontend keeps its own copy of. `tests/config/backendConstants.json`
//! is generated here; `tests/config/backendConstants.test.ts` checks the frontend
//! copies against it, so changing either side alone fails a test. After an
//! intended change, regenerate with
//! `CC_SWITCH_UPDATE_GOLDEN=1 cargo test backend_constants_match_shared_fixture`
//! and update the frontend copy.
use serde_json::{json, Map, Value};

/// 两边判断「DeepSeek 峰谷计价开关默认开不开」必须一致的地址。
const PEAK_PRICING_URLS: &[&str] = &[
    "https://api.deepseek.com/anthropic",
    "HTTPS://API.DEEPSEEK.COM",
    "https://dashscope.aliyuncs.com/apps/anthropic",
    "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
    "https://api.minimax.cn/v1",
    "https://api.minimaxi.com/anthropic",
    "https://api.minimax.io/anthropic",
    "https://api.cline.bot/api/v1",
    "https://ollama.com",
    "https://api.commandcode.ai/provider/v1",
    "https://opencode.ai/zen/go",
    "https://opencode.ai/inference/go/anthropic",
    // Zen 和 Go 同域名，但 Zen 是固定价
    "https://opencode.ai/zen/v1",
    "https://opencode.ai/inference/v1",
    "https://aihubmix.com/v1",
    "https://ark.cn-beijing.volces.com/api/v3",
    "https://api.lkeap.cloud.tencent.com/plan/anthropic",
    "http://localhost:11434",
    "https://ollama.com.example.com/v1",
    "https://relay.example.com/api.deepseek.com",
];

/// Base URLs whose coding-plan detection both sides must agree on.
/// Web 的 Token Plan 没有 ZenMux / 火山方舟，上游这几条样本不收。
const CODING_PLAN_URLS: &[&str] = &[
    "https://api.kimi.com/coding/",
    "HTTPS://API.KIMI.COM/CODING/v1",
    // 海外/Global 变体（api.kimi.ai）：Kimi For Coding Global 预设，形态同国内
    "https://api.kimi.ai/coding",
    "https://api.kimi.ai/coding/",
    "HTTPS://API.KIMI.AI/CODING/v1",
    // 近似 host 出现在路径或子域里不算数（前端 regex 同样不命中）
    "https://api.kimi.ai.evil.example/coding",
    "https://open.bigmodel.cn/api/anthropic",
    "https://api.z.ai/api/anthropic",
    "https://api.minimaxi.com/anthropic",
    "https://api.minimax.io/anthropic",
    "https://api.minimax.cn/v1",
    "https://api.minimax.cn.example.com/v1",
    "https://opencode.ai/zen/go/v1",
    "https://opencode.ai/inference/go/anthropic",
    "https://opencode.ai/inference/go/openai/v1",
    "https://opencode.ai/zen/v1",
    "https://api.commandcode.ai/provider",
    "https://api.commandcode.ai/provider/v1",
    // /providers continues past the /provider path boundary, so detection
    // must return null (same rule as the frontend regex).
    "https://api.commandcode.ai/providers",
    "https://ollama.com",
    "https://ollama.com/v1",
    // Local Ollama has no plan quota; a look-alike host or ollama.com in a
    // path must not be mistaken for Ollama Cloud.
    "http://localhost:11434",
    "https://ollama.com.example.com/v1",
    "https://proxy.example.com/ollama.com/v1",
    "https://token-plan-cn.xiaomimimo.com/anthropic",
    "https://token-plan-cn.xiaomimimo.com/v1",
    // MiMo pay-as-you-go uses a different key and is a balance provider, not a plan.
    "https://api.xiaomimimo.com/anthropic",
    "https://api.openkodo.ai",
    "https://api.openkodo.ai/v1",
    // The pre-rename host still serves the same accounts.
    "https://api.openkodo.dev/v1",
    "https://openkodo.ai",
    "https://relay.example.com/api.openkodo.ai/v1",
    // StepFun Step Plan (CN & Oversea); pay-as-you-go /v1 stays on balance detection.
    "https://api.stepfun.com/step_plan",
    "https://api.stepfun.com/step_plan/v1",
    "https://api.stepfun.ai/step_plan",
    "https://api.stepfun.ai/step_plan/v1",
    "HTTPS://API.STEPFUN.AI/STEP_PLAN/v1",
    "https://api.stepfun.com/v1",
    "https://api.stepfun.ai/v1",
    "https://api.stepfun.com.evil.example/step_plan/v1",
    "https://api.stepfun.com/step_planner/v1",
    "https://api.openai.com/v1",
    // Hosts are matched on label boundaries (port and trailing dot allowed);
    // a plan host inside a relay's path or query, or a look-alike suffix, is not.
    // Web has no ZenMux / Volcengine plans, so upstream's samples for them are left out.
    "https://api.kimi.com:443/coding/v1",
    "https://opencode.ai./zen/go",
    "https://relay.example.com/api.kimi.com/coding/v1",
    "https://relay.example.com/v1?upstream=https://open.bigmodel.cn",
    "https://api.z.ai.relay.example.com/api/anthropic",
    "https://relay.example.com/api.commandcode.ai/provider",
    // A schemeless URL carrying a plan URL in its query is the relay, not the plan.
    "relay.example.com/v1?upstream=https://api.kimi.com/coding",
    "api.kimi.com/v1?next=https://relay.example.com/coding",
];

/// Base URLs whose balance-provider detection both sides must agree on.
const BALANCE_URLS: &[&str] = &[
    "https://api.deepseek.com",
    "https://api.deepseek.com/v1",
    "https://api.stepfun.ai/v1",
    "https://api.stepfun.com/v1",
    "https://api.siliconflow.cn/v1",
    "https://api.siliconflow.com/v1",
    "https://openrouter.ai/api/v1",
    "https://api.novita.ai/openai",
    "https://api.xiaomimimo.com/anthropic",
    "https://api.xiaomimimo.com/v1",
    "https://api.minimax.io/anthropic",
    "https://api.minimax.cn/v1",
    "https://api.minimaxi.com/v1",
    "https://api.minimax.io.example.com/v1",
    // 88API answers on 88api.ai and on its mainland China domain 88api.net,
    // over HTTPS only.
    "https://api.88api.ai",
    "https://api.88api.net/v1",
    "https://88api.net./v1",
    "HTTPS://API.88API.NET:443/v1",
    "http://api.88api.net/v1",
    "https://88api.net.example.com/v1",
    "https://example.com/88api.net/v1",
    "api.88api.net/v1",
    // The MiMo Token Plan host takes a tp- key that cannot read the account balance.
    "https://token-plan-cn.xiaomimimo.com/v1",
    "HTTPS://API.DEEPSEEK.COM:443/v1",
    "https://api.deepseek.com./v1",
    // A balance host inside a relay's path or query, or a look-alike suffix, is the relay.
    "https://relay.example.com/openrouter.ai/api/v1",
    "https://relay.example.com/v1?upstream=https://api.novita.ai",
    "https://api.deepseek.com.relay.example.com/v1",
    "https://notopenrouter.ai/api/v1",
    "relay.example.com/v1?upstream=https://api.stepfun.ai",
    // Any URL scheme is stripped, not only http(s).
    "wss://api.deepseek.com/v1",
    "https://api.openai.com/v1",
];

#[test]
fn backend_constants_match_shared_fixture() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/config/backendConstants.json");
    let coding_plan: Map<String, Value> = CODING_PLAN_URLS
        .iter()
        .map(|url| {
            let id = crate::services::coding_plan::detect_provider_id(url);
            (url.to_string(), json!(id))
        })
        .collect();
    let balance: Map<String, Value> = BALANCE_URLS
        .iter()
        .map(|url| {
            let id = crate::services::balance::detect_provider_id(url);
            (url.to_string(), json!(id))
        })
        .collect();
    let peak_pricing: Map<String, Value> = PEAK_PRICING_URLS
        .iter()
        .map(|url| {
            let on = crate::proxy::usage::peak_pricing::on_by_default(url);
            (url.to_string(), json!(on))
        })
        .collect();
    let constants = json!({
        "copilotReasoningEfforts": crate::copilot_config::REASONING_EFFORTS,
        "codexReservedModelProviderIds": crate::codex_config::CODEX_RESERVED_MODEL_PROVIDER_IDS,
        "codexWireApis": {
            "chat": crate::codex_config::CHAT_WIRE_APIS,
            "anthropic": crate::codex_config::ANTHROPIC_WIRE_APIS,
            "geminiNative": crate::codex_config::GEMINI_NATIVE_WIRE_APIS,
        },
        "hermesProviderSource": {
            "field": crate::hermes_config::PROVIDER_SOURCE_FIELD,
            "customList": crate::hermes_config::PROVIDER_SOURCE_CUSTOM_LIST,
            "dict": crate::hermes_config::PROVIDER_SOURCE_DICT,
        },
        "codingPlanProviderByUrl": coding_plan,
        "balanceProviderByUrl": balance,
        "peakPricingByUrl": peak_pricing,
        "kimiMonthlyTiers": [
            crate::services::subscription::TIER_KIMI_MONTHLY_TOTAL,
            crate::services::subscription::TIER_KIMI_MONTHLY_CODE,
        ],
        "features": crate::scope::Feature::ALL.map(crate::scope::Feature::as_str),
    });
    let expected = serde_json::to_string_pretty(&constants).unwrap() + "\n";
    if std::env::var_os("CC_SWITCH_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &expected).unwrap();
    }
    // Windows 上 git 可能把夹具检出成 CRLF，与 appSpecs.json 一样按 LF 比。
    let actual = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        actual, expected,
        "tests/config/backendConstants.json is out of date; after an intended change, regenerate it with CC_SWITCH_UPDATE_GOLDEN=1 and update the frontend copy"
    );
}
