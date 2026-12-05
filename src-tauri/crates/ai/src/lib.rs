//! AI assistant core: redaction, prompt building and provider request bodies.
//! No network code here; the app sends exactly the body built (and shown) here.
//! The assistant can only suggest; suggestions map to a fixed allow-list of
//! in-app destinations, never to actions.

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Redaction {
    pub usernames: bool,
    pub paths: bool,
    pub hostnames: bool,
    pub ips: bool,
    pub macs: bool,
    pub serials: bool,
}

impl Redaction {
    pub fn all() -> Self {
        Self { usernames: true, paths: true, hostnames: true, ips: true, macs: true, serials: true }
    }
}

/// Facts about this PC the redactor must hide.
#[derive(Debug, Clone, Default)]
pub struct Identity {
    pub username: String,
    pub hostname: String,
    pub home: String,
    /// Known serial numbers / unique IDs (disk, BIOS, battery…).
    pub serials: Vec<String>,
}

fn replace_ci(text: &str, needle: &str, with: &str) -> String {
    if needle.len() < 2 {
        return text.to_string();
    }
    let re = Regex::new(&format!("(?i){}", regex::escape(needle))).expect("escaped regex");
    re.replace_all(text, with).to_string()
}

pub fn redact(text: &str, r: &Redaction, id: &Identity) -> String {
    let mut t = text.to_string();
    if r.paths && !id.home.is_empty() {
        t = replace_ci(&t, &id.home, "%USERPROFILE%");
        // Any other C:\Users\<name> path.
        let re = Regex::new(r"(?i)([A-Z]:\\Users\\)[^\\/\s:*?<>|]+").unwrap();
        t = re.replace_all(&t, "${1}[user]").to_string();
    }
    if r.usernames && !id.username.is_empty() {
        t = replace_ci(&t, &id.username, "[user]");
    }
    if r.hostnames && !id.hostname.is_empty() {
        t = replace_ci(&t, &id.hostname, "[pc-name]");
    }
    if r.serials {
        for s in &id.serials {
            if s.trim().len() >= 4 {
                t = replace_ci(&t, s.trim(), "[serial]");
            }
        }
    }
    if r.macs {
        let re = Regex::new(r"\b(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b").unwrap();
        t = re.replace_all(&t, "[mac]").to_string();
    }
    if r.ips {
        let v4 = Regex::new(r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b").unwrap();
        t = v4.replace_all(&t, "[ip]").to_string();
        // Broad candidate match, then keep only real IPv6 addresses (so times like 12:30:45 survive).
        let v6 = Regex::new(r"(?i)[0-9a-f]{0,4}(?::[0-9a-f]{0,4}){2,7}(?:%\w+)?").unwrap();
        t = v6
            .replace_all(&t, |c: &regex::Captures| {
                let s = &c[0];
                let addr = s.split('%').next().unwrap_or(s);
                if addr.parse::<std::net::Ipv6Addr>().is_ok() { "[ip]".to_string() } else { s.to_string() }
            })
            .to_string();
    }
    t
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    SummariseHealth,
    ExplainMetric,
    InterpretErrors,
    Troubleshoot,
}

/// In-app destinations the assistant may suggest. Nothing else is ever offered as a button.
pub const SUGGESTIONS: &[(&str, &str, &str)] = &[
    ("open_cleanup", "Review temporary files", "/storage?tab=cleanup"),
    ("open_space", "See what takes space", "/storage?tab=analyser"),
    ("open_processes", "Look at running processes", "/processes"),
    ("open_startup", "Review startup programs", "/performance"),
    ("open_memory", "Check memory pressure", "/performance"),
    ("open_network_diag", "Run network diagnostics", "/network?tab=diagnostics"),
    ("open_sensors", "Check sensors", "/hardware"),
    ("open_updates", "Open Windows Update", "ms-settings:windowsupdate"),
];

/// Deliberately free of the app's name: it is personal (it matches the owner's nickname and PC name).
pub const SYSTEM_PROMPT: &str = "You are the assistant inside a Windows PC control centre app. \
Explain clearly and briefly in plain English. Use only the data provided; if something is not in the data, say you cannot tell. \
Never claim to have done anything: you cannot run commands or change the PC. \
At the end you may suggest up to three next steps using lines of the form `SUGGEST: <id>` where <id> is one of: ";

pub fn system_prompt() -> String {
    format!("{SYSTEM_PROMPT}{}.", SUGGESTIONS.iter().map(|s| s.0).collect::<Vec<_>>().join(", "))
}

pub fn user_prompt(intent: Intent, question: &str, context: &str) -> String {
    let task = match intent {
        Intent::SummariseHealth => "Summarise this PC's health from the data below. Point out anything that needs attention and why.",
        Intent::ExplainMetric => "Explain what this metric means, whether the current value is normal, and what affects it.",
        Intent::InterpretErrors => "These are recent errors from the Windows Event Log. Explain what they likely mean, which matter, and which are usually harmless.",
        Intent::Troubleshoot => "Help with the question below using the PC data provided. Give safe, step-by-step troubleshooting.",
    };
    let q = if question.trim().is_empty() { String::new() } else { format!("\n\nQuestion: {}", question.trim()) };
    format!("{task}{q}\n\nPC data:\n{context}")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub provider: String,
    pub url: String,
    /// Header names only; the key is added at send time and never shown or logged.
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

/// Builds the exact HTTP request for a provider.
pub fn build_request(provider: &str, model: &str, base_url: &str, system: &str, user: &str) -> Result<Request, String> {
    match provider {
        "ollama" => {
            let base = base_url.trim_end_matches('/');
            if !(base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost")) {
                return Err("Ollama must run on this PC (http://127.0.0.1 or http://localhost)".into());
            }
            Ok(Request {
                provider: provider.into(),
                url: format!("{base}/api/chat"),
                headers: vec![("Content-Type".into(), "application/json".into())],
                body: json!({ "model": model, "stream": false, "messages": [{ "role": "system", "content": system }, { "role": "user", "content": user }] }),
            })
        }
        "anthropic" => Ok(Request {
            provider: provider.into(),
            url: "https://api.anthropic.com/v1/messages".into(),
            headers: vec![("Content-Type".into(), "application/json".into()), ("anthropic-version".into(), "2023-06-01".into()), ("x-api-key".into(), "•••• (from Windows Credential Manager)".into())],
            body: json!({ "model": model, "max_tokens": 1024, "system": system, "messages": [{ "role": "user", "content": user }] }),
        }),
        "openai" => {
            let base = if base_url.trim().is_empty() || base_url.contains("11434") { "https://api.openai.com".to_string() } else { base_url.trim_end_matches('/').to_string() };
            if !base.starts_with("https://") {
                return Err("Cloud providers must use https://".into());
            }
            Ok(Request {
                provider: provider.into(),
                url: format!("{base}/v1/chat/completions"),
                headers: vec![("Content-Type".into(), "application/json".into()), ("Authorization".into(), "Bearer •••• (from Windows Credential Manager)".into())],
                body: json!({ "model": model, "messages": [{ "role": "system", "content": system }, { "role": "user", "content": user }] }),
            })
        }
        other => Err(format!("unknown provider '{other}'")),
    }
}

/// Pulls the reply text out of a provider response.
pub fn response_text(provider: &str, v: &Value) -> Option<String> {
    match provider {
        "ollama" => v["message"]["content"].as_str().map(str::to_string),
        "anthropic" => v["content"].as_array().map(|a| a.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")),
        "openai" => v["choices"][0]["message"]["content"].as_str().map(str::to_string),
        _ => None,
    }
}

/// Splits `SUGGEST: id` lines off the reply, keeping only allow-listed ids.
pub fn split_suggestions(text: &str) -> (String, Vec<&'static str>) {
    let mut keep = Vec::new();
    let mut ids = Vec::new();
    for line in text.lines() {
        let t = line.trim().trim_start_matches(['-', '*', ' ']);
        if let Some(id) = t.strip_prefix("SUGGEST:").or_else(|| t.strip_prefix("Suggest:")) {
            if let Some(s) = SUGGESTIONS.iter().find(|s| s.0 == id.trim().trim_matches('`')) {
                if !ids.contains(&s.0) {
                    ids.push(s.0);
                }
            }
            continue;
        }
        keep.push(line);
    }
    (keep.join("\n").trim().to_string(), ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> Identity {
        Identity { username: "alice".into(), hostname: "DESKTOP-7Q2X".into(), home: r"C:\Users\alice".into(), serials: vec!["S6ABC123XYZ".into()] }
    }

    /// Golden: identifying details never survive redaction when it is on.
    #[test]
    fn golden_redacts_identifying_details() {
        let text = r"User alice on DESKTOP-7Q2X (desktop-7q2x.local) opened C:\Users\alice\Downloads\x.exe and C:\Users\other\a.txt.
IP 192.168.0.160, gateway 192.168.0.1, IPv6 fe80::1c2b:3d4e:5f60:7182, MAC 00-1A-2B-3C-4D-5E, disk serial S6ABC123XYZ.";
        let out = redact(text, &Redaction::all(), &id());
        for leak in ["alice", "DESKTOP-7Q2X", "desktop-7q2x.local", "192.168", "fe80::", "00-1A-2B", "S6ABC123XYZ", r"Users\other"] {
            assert!(!out.to_lowercase().contains(&leak.to_lowercase()), "leaked {leak}: {out}");
        }
        assert!(out.contains(r"%USERPROFILE%\Downloads\x.exe"));
        assert!(out.contains("[ip]") && out.contains("[mac]") && out.contains("[serial]") && out.contains("[pc-name]"));
    }

    /// Golden: the fixed prompt text never carries the app's personal name.
    #[test]
    fn golden_system_prompt_has_no_personal_name() {
        assert!(!system_prompt().to_lowercase().contains("maroon"));
    }

    #[test]
    fn redaction_can_be_turned_off_per_kind() {
        let r = Redaction { ips: false, ..Redaction::all() };
        assert!(redact("IP 10.0.0.5", &r, &id()).contains("10.0.0.5"));
        assert!(!redact("x alice x", &r, &id()).contains("alice"));
    }

    #[test]
    fn times_are_not_mistaken_for_ipv6() {
        let out = redact("Crashed at 12:30:45 and ::1 loopback", &Redaction::all(), &id());
        assert!(out.contains("12:30:45"), "{out}");
        assert!(out.contains("[ip] loopback"), "{out}");
    }

    #[test]
    fn version_numbers_are_not_mistaken_for_ips() {
        let out = redact("Driver 32.0.16.2140 and 1.2.3", &Redaction::all(), &id());
        // 32.0.16.2140 is not a valid IPv4 (2140 > 255).
        assert!(out.contains("32.0.16.2140"), "{out}");
    }

    #[test]
    fn requests_are_built_per_provider() {
        let o = build_request("ollama", "llama3.2", "http://127.0.0.1:11434", "sys", "hi").unwrap();
        assert_eq!(o.url, "http://127.0.0.1:11434/api/chat");
        assert!(build_request("ollama", "m", "http://evil.example", "s", "u").is_err());
        let a = build_request("anthropic", "claude-sonnet-5-5", "", "sys", "hi").unwrap();
        assert_eq!(a.body["system"], "sys");
        assert!(a.headers.iter().all(|(_, v)| !v.starts_with("sk-")), "keys never in the preview");
        assert!(build_request("openai", "gpt", "http://insecure", "s", "u").is_err());
    }

    #[test]
    fn suggestions_are_allow_listed() {
        let (text, ids) = split_suggestions("Disk is nearly full.\nSUGGEST: open_cleanup\nSUGGEST: rm_rf_everything\n- SUGGEST: open_space");
        assert_eq!(text, "Disk is nearly full.");
        assert_eq!(ids, vec!["open_cleanup", "open_space"]);
    }

    #[test]
    fn extracts_reply_text() {
        assert_eq!(response_text("ollama", &json!({"message": {"content": "hi"}})), Some("hi".into()));
        assert_eq!(response_text("anthropic", &json!({"content": [{"type": "text", "text": "a"}, {"type": "text", "text": "b"}]})), Some("a\nb".into()));
        assert_eq!(response_text("openai", &json!({"choices": [{"message": {"content": "x"}}]})), Some("x".into()));
    }
}
