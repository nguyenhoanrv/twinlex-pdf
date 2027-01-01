//! Subscriptions that can pay for a translation. Which model prefixes are plans is decided by the gateway (`billing` in its provider table); it
//! is kept here because results and the run log name the plan without loading that table.

pub struct Plan {
    pub name: &'static str,
    /// Where the user sees how much of the plan is used.
    pub usage_url: Option<&'static str>,
    /// Where to get the plan's own key, for plans without a sign-in: the provider's ordinary key, paid per use, does not use the plan.
    pub key_url: Option<&'static str>,
}

const fn signed_in(name: &'static str, usage_url: Option<&'static str>) -> Plan {
    Plan { name, usage_url, key_url: None }
}

const fn with_key(name: &'static str, key_url: &'static str) -> Plan {
    Plan { name, usage_url: None, key_url: Some(key_url) }
}

const XIAOMI_KEYS: &str = "https://platform.xiaomimimo.com/#/console/plan-manage";

pub const PLANS: [(&str, Plan); 16] = [
    ("claude", signed_in("Claude", Some("https://claude.ai/new#settings/usage"))),
    // This page also manages which apps may use the plan.
    ("chatgpt", signed_in("ChatGPT", Some("https://chatgpt.com/settings/usage"))),
    ("kimi-code", signed_in("Kimi Code", None)),
    ("meta-muse", signed_in("Meta Muse", None)),
    ("supergrok", signed_in("SuperGrok / X Premium", None)),
    ("kimi-coding", with_key("Kimi For Coding", "https://www.kimi.com/help/kimi-code/membership-guide")),
    ("opencode-go", with_key("OpenCode Go", "https://opencode.ai/console/api#personal-api-keys")),
    ("qwen-token-plan", with_key("Qwen Token Plan", "https://www.alibabacloud.com/help/en/model-studio/token-plan-team-quickstart")),
    ("qwen-token-plan-cn", with_key("Qwen Token Plan", "https://help.aliyun.com/en/model-studio/token-plan-team-quickstart")),
    ("qwen-token-plan-individual", with_key("Qwen Token Plan", "https://www.alibabacloud.com/help/en/model-studio/token-plan-personal-overview")),
    ("qwen-token-plan-individual-cn", with_key("Qwen Token Plan", "https://help.aliyun.com/en/model-studio/token-plan-personal-overview")),
    ("xiaomi-token-plan-ams", with_key("Xiaomi Token Plan", XIAOMI_KEYS)),
    ("xiaomi-token-plan-cn", with_key("Xiaomi Token Plan", XIAOMI_KEYS)),
    ("xiaomi-token-plan-sgp", with_key("Xiaomi Token Plan", XIAOMI_KEYS)),
    ("zai", with_key("GLM Coding Plan", "https://z.ai/manage-apikey/apikey-list")),
    ("zai-coding-cn", with_key("GLM Coding Plan", "https://bigmodel.cn/coding-plan/personal/overview")),
];

/// The plan that pays for `model`, or `None` when it is paid per use.
pub fn plan_of(model: Option<&str>) -> Option<&'static Plan> {
    let (prefix, _) = model?.split_once('/')?;
    PLANS.iter().find(|(p, _)| *p == prefix).map(|(_, plan)| plan)
}

/// The account `model` is signed in with, or `None` when it is called with a key.
pub fn account_of(model: Option<&str>) -> Option<&'static str> {
    if model?.starts_with("openrouter-account/") {
        return Some("OpenRouter"); // a sign-in, but paid per use
    }
    plan_of(model).filter(|plan| plan.key_url.is_none()).map(|plan| plan.name)
}
