//! Past sessions: every transcript Claude Code kept (`<projects>/<project>/<sessionId>.jsonl`),
//! read into what search looks through.
//!
//! The transcript format is internal to Claude Code, so every field is read defensively and
//! all knowledge of its shape stays in this file.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::system::{in_parallel, millis};

/// A session as search sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub branch: String,
    /// When the transcript last changed, in milliseconds.
    pub last_at: Option<u64>,
    /// What it takes on disk, in bytes: its transcript and its folder (subagents, large
    /// tool output).
    pub size: u64,
    /// The model of its last reply, as Claude Code names it ("claude-opus-5-5"); empty when
    /// none said.
    pub model: String,
    /// The context its last reply was given, in tokens: what the conversation holds now.
    pub context: Option<u64>,
    /// How hard the model was asked to think on the last request ("medium"); empty when not
    /// recorded, as by Claude Code versions before it was.
    pub effort: String,
    /// The conversation's words: your prompts and Claude's replies.
    pub text: String,
}

/// Whether `name` is a full session id (a UUID), as transcript files are named.
pub fn is_session_id(name: &str) -> bool {
    let parts: Vec<&str> = name.split('-').collect();
    parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The fields a transcript is read for; anything else in it is left alone.
#[derive(Default)]
struct Reading {
    custom_title: String,
    agent_name: String,
    ai_title: String,
    first_prompt: String,
    cwd: String,
    branch: String,
    model: String,
    context: Option<u64>,
    words: Vec<String>,
}

/// What search keeps of a transcript: title, folder, branch and the conversation's words.
/// `None` when it holds no words.
pub fn read_transcript(id: &str, text: &str, last_at: Option<u64>, size: u64) -> Option<Session> {
    let mut r = Reading::default();
    // The last request of the conversation itself, not of a subagent or a side task. Only that
    // one is read: requests are long lines.
    let mut last_request = None;
    for line in text.lines() {
        if line.contains("\"type\":\"api-request\"") && line.contains("\"querySource\":\"repl_main_thread\"") {
            last_request = Some(line);
            continue;
        }
        // Cheap pre-filter: most lines are tool output or bookkeeping. Claude Code writes
        // compact JSON, so the tags are found as they are written here.
        if !["\"type\":\"user\"", "\"type\":\"assistant\"", "-title\"", "\"type\":\"agent-name\""]
            .iter()
            .any(|tag| line.contains(tag))
        {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue }; // a line being written now
        let string = |key: &str| entry.get(key).and_then(Value::as_str);
        match entry.get("type").and_then(Value::as_str) {
            Some("custom-title") => set_if_nonempty(&mut r.custom_title, string("customTitle")),
            Some("agent-name") => set_if_nonempty(&mut r.agent_name, string("agentName")),
            Some("ai-title") => set_if_nonempty(&mut r.ai_title, string("aiTitle")),
            Some(kind @ ("user" | "assistant")) => {
                // Subagents, injected context and compaction summaries are not the conversation.
                let flagged = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
                if flagged("isSidechain") || flagged("isMeta") || flagged("isCompactSummary") {
                    continue;
                }
                // The folder it started in: its transcript is filed under it, and `claude
                // --resume` finds it from there. Later lines may say where a shell went since.
                if r.cwd.is_empty() {
                    set_if_nonempty(&mut r.cwd, string("cwd"));
                }
                set_if_nonempty(&mut r.branch, string("gitBranch"));
                if kind == "assistant" {
                    read_reply_model(&entry, &mut r);
                }
                let said = message_text(entry.pointer("/message/content"));
                if said.is_empty() {
                    continue;
                }
                if kind == "user" && r.first_prompt.is_empty() && !said.starts_with('<') {
                    r.first_prompt = one_line(&said);
                }
                r.words.push(said);
            }
            _ => {}
        }
    }
    if r.words.is_empty() {
        return None;
    }
    let named = [&r.custom_title, &r.agent_name, &r.ai_title].into_iter().find(|t| !t.is_empty());
    let title = match named {
        Some(name) => one_line(name),
        None => r.first_prompt.chars().take(TITLE_CHARS).collect(),
    };
    let effort = last_request
        .and_then(|line| serde_json::from_str::<Value>(line).ok())
        .and_then(|request| request.pointer("/params/output_config/effort")?.as_str().map(str::to_string))
        .unwrap_or_default();
    let text = r.words.join("\n\n");
    Some(Session {
        id: id.to_string(),
        title,
        cwd: r.cwd,
        branch: r.branch,
        last_at,
        size,
        model: r.model,
        context: r.context,
        effort,
        text,
    })
}

/// A reply's model and the context it was given: its input, read from the cache or not.
/// Claude Code's own stand-in replies (errors, interruptions) name the model `<synthetic>`
/// and say nothing of the conversation, so they are skipped.
fn read_reply_model(entry: &Value, r: &mut Reading) {
    let model = entry.pointer("/message/model").and_then(Value::as_str).unwrap_or("");
    if model.is_empty() || model.starts_with('<') {
        return;
    }
    model.clone_into(&mut r.model);
    let usage = |key: &str| entry.pointer(&format!("/message/usage/{key}")).and_then(Value::as_u64).unwrap_or(0);
    let tokens = usage("input_tokens") + usage("cache_creation_input_tokens") + usage("cache_read_input_tokens");
    if tokens > 0 {
        r.context = Some(tokens);
    }
}

/// How much of the first prompt titles a session that has no title of its own.
const TITLE_CHARS: usize = 80;

/// Replaces `field` only with a value that says something: a later empty value keeps the last one.
fn set_if_nonempty(field: &mut String, value: Option<&str>) {
    if let Some(value) = value.filter(|v| !v.is_empty()) {
        value.clone_into(field);
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of one message: a string, or the text blocks of a list. Tool calls, tool
/// results, thinking and attachments are left out.
fn message_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => clean(text),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .map(clean)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Without what Claude Code adds to a turn: `<system-reminder>` blocks go whole; other tags
/// (`<command-name>`, `<task-notification>`) go, and the words inside them stay searchable.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        if let Some(body) = tail.strip_prefix("<system-reminder>") {
            rest = body.find("</system-reminder>").map_or("", |end| &body[end + "</system-reminder>".len()..]);
        } else if let Some(len) = tag_len(tail) {
            out.push(' ');
            rest = &tail[len..];
        } else {
            out.push('<');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// The length of a tag such as `<b>`, `</command-name>` at the start of `text`, if one is there.
fn tag_len(text: &str) -> Option<usize> {
    let inner = text.strip_prefix("</").or_else(|| text.strip_prefix('<'))?;
    let mut chars = inner.char_indices();
    let (_, first) = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (index, c) in chars {
        if c == '>' {
            return Some(text.len() - inner.len() + index + 1);
        }
        if !(c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return None;
        }
    }
    None
}

/// Each project folder and the names in it.
pub fn project_listings(projects: &Path) -> Vec<(PathBuf, Vec<String>)> {
    let Ok(entries) = fs::read_dir(projects) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let names = fs::read_dir(e.path())
                .map(|names| names.flatten().map(|n| n.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            (e.path(), names)
        })
        .collect()
}

/// Every session that left a transcript, ended or not. Claude Code deletes transcripts after
/// `cleanupPeriodDays` (30 by default), so older sessions are gone. Project folders are read in
/// parallel: reading is most of the start-up time.
pub fn past_sessions(projects: &Path) -> Vec<Session> {
    in_parallel(project_listings(projects), |(dir, names)| read_project(&dir, &names)).into_iter().flatten().collect()
}

/// The bytes of every file under `dir`, links not followed; 0 when there is no such folder.
fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_size(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// The sessions of one project folder.
fn read_project(dir: &Path, names: &[String]) -> Vec<Session> {
    names
        .iter()
        .filter_map(|name| {
            // Top-level transcripts only: subagents keep theirs in a folder of the session's own.
            let id = name.strip_suffix(".jsonl").filter(|id| is_session_id(id))?;
            let path = dir.join(name);
            let bytes = fs::read(&path).ok()?; // unreadable, or gone meanwhile
            // Lossy: a transcript being written can end in half a character.
            let text = String::from_utf8_lossy(&bytes);
            let last_at = fs::metadata(&path).and_then(|m| m.modified()).ok().map(millis);
            let size = bytes.len() as u64 + folder_size(&dir.join(id));
            read_transcript(id, &text, last_at, size)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Scratch;

    const ID: &str = "aa9d7fc7-4621-4ac4-93dd-bf8227cf0fc3";

    fn line(value: serde_json::Value) -> String {
        value.to_string()
    }

    #[test]
    fn keeps_the_conversation_words_and_a_title_and_nothing_else() {
        let text = [
            line(serde_json::json!({"type":"user","cwd":"/work/app","gitBranch":"main","message":{"content":"Fix the <b>refund</b> rounding<system-reminder>secret</system-reminder>"}})),
            line(serde_json::json!({"type":"assistant","cwd":"/work/app/sub","message":{"content":[{"type":"text","text":"Done."},{"type":"tool_use","name":"Bash"}]}})),
            line(serde_json::json!({"type":"user","isMeta":true,"message":{"content":"injected"}})),
            line(serde_json::json!({"type":"user","isSidechain":true,"message":{"content":"subagent"}})),
            "{\"type\":\"user\",\"message\":".to_string(), // being written
        ]
        .join("\n");
        let read = read_transcript("id", &text, Some(7), 0).unwrap();
        assert_eq!((read.id.as_str(), read.last_at), ("id", Some(7)));
        assert_eq!(read.title, "Fix the refund rounding");
        assert_eq!(read.cwd, "/work/app", "the folder it started in");
        assert_eq!(read.branch, "main");
        assert_eq!(read.text, "Fix the  refund  rounding\n\nDone.");
    }

    #[test]
    fn a_title_set_in_claude_code_wins_over_the_first_prompt() {
        let text = [
            line(serde_json::json!({"type":"user","message":{"content":"hello"}})),
            line(serde_json::json!({"type":"ai-title","aiTitle":"Greeting"})),
            line(serde_json::json!({"type":"custom-title","customTitle":"My  name"})),
        ]
        .join("\n");
        assert_eq!(read_transcript("id", &text, None, 0).unwrap().title, "My name");
        assert_eq!(read_transcript("id", "", None, 0), None);
    }

    #[test]
    fn the_last_real_reply_says_the_model_and_the_context() {
        let reply = |model: &str, input: u64, read: u64| {
            line(serde_json::json!({"type":"assistant","message":{"model":model,"content":"ok",
                "usage":{"input_tokens":input,"cache_creation_input_tokens":100,"cache_read_input_tokens":read,"output_tokens":9}}}))
        };
        let text = [
            line(serde_json::json!({"type":"user","message":{"content":"hello"}})),
            reply("claude-sonnet-5-5", 10, 1_000),
            reply("claude-opus-5-5", 20, 215_000),
            // An interruption: Claude Code's stand-in, which says nothing of the conversation.
            line(serde_json::json!({"type":"assistant","message":{"model":"<synthetic>","content":"No response","usage":{"input_tokens":0}}})),
        ]
        .join("\n");
        let session = read_transcript("id", &text, None, 0).unwrap();
        assert_eq!((session.model.as_str(), session.context), ("claude-opus-5-5", Some(215_120)));
        assert_eq!(session.effort, "", "no request recorded");
    }

    #[test]
    fn the_effort_is_the_last_request_of_the_conversation_itself() {
        let request = |source: &str, effort: &str| {
            line(
                serde_json::json!({"type":"api-request","querySource":source,"params":{"model":"claude-opus-5-5","output_config":{"effort":effort}}}),
            )
        };
        let text = [
            request("repl_main_thread", "low"),
            line(serde_json::json!({"type":"user","message":{"content":"hello"}})),
            request("repl_main_thread", "medium"),
            request("agent:explore", "high"),
        ]
        .join("\n");
        assert_eq!(read_transcript("id", &text, None, 0).unwrap().effort, "medium");
        let quiet =
            read_transcript("id", &line(serde_json::json!({"type":"user","message":{"content":"hi"}})), None, 0);
        assert_eq!(quiet.map(|s| (s.model, s.context)), Some((String::new(), None)));
    }

    #[test]
    fn compaction_summaries_are_skipped_and_a_long_first_prompt_is_cut() {
        let long = "word ".repeat(40);
        let text = [
            line(serde_json::json!({"type":"user","isCompactSummary":true,"message":{"content":"summary"}})),
            line(serde_json::json!({"type":"user","message":{"content":long}})),
        ]
        .join("\n");
        let read = read_transcript("id", &text, None, 0).unwrap();
        assert_eq!(read.title.chars().count(), TITLE_CHARS);
        assert!(!read.text.contains("summary"));
    }

    #[test]
    fn a_reminder_with_no_end_hides_the_rest_of_its_message() {
        assert_eq!(clean("keep this <system-reminder>being written"), "keep this");
    }

    #[test]
    fn past_sessions_reads_transcripts_only_even_one_cut_mid_character() {
        let scratch = Scratch::new();
        let project = scratch.path().join("-work-app");
        fs::create_dir_all(project.join(format!("{ID}/subagents"))).unwrap();
        let said = line(serde_json::json!({"type":"user","message":{"content":"refund"}}));
        let mut cut = format!("{said}\n").into_bytes();
        cut.push(0xc3); // the first byte of a two-byte character, as a write in progress leaves it
        fs::write(project.join(format!("{ID}.jsonl")), cut).unwrap();
        fs::write(project.join(format!("{ID}/subagents/agent-1.jsonl")), &said).unwrap();
        fs::write(project.join("notes.jsonl"), &said).unwrap();
        let sessions = past_sessions(scratch.path());
        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, [ID]);
        assert!(sessions[0].last_at.is_some());
        let transcript = fs::metadata(project.join(format!("{ID}.jsonl"))).unwrap().len();
        assert_eq!(sessions[0].size, transcript + said.len() as u64, "the transcript and its folder");
        assert!(past_sessions(&scratch.path().join("missing")).is_empty());
    }

    #[test]
    fn session_ids_are_uuids() {
        assert!(is_session_id(ID));
        assert!(!is_session_id("aa9d7fc7"));
        assert!(!is_session_id("../../etc/passwd"));
    }
}
