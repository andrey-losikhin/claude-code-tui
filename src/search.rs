use crate::workspace::{Entry, Target};
use std::io::{self, BufRead, Read};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc,
};

#[derive(Clone)]
pub struct Source {
    pub id: String,
    pub project: PathBuf,
    pub title: String,
    pub path: PathBuf,
    pub note: bool,
}
pub struct SearchResult {
    pub generation: u64,
    pub entries: Vec<Entry>,
    pub skipped: usize,
    pub limited: bool,
}
pub struct SearchWorker {
    sender: mpsc::SyncSender<(u64, String, Vec<Source>)>,
    receiver: mpsc::Receiver<SearchResult>,
    generation: Arc<AtomicU64>,
}
impl SearchWorker {
    pub fn new() -> Self {
        let (sender, requests) = mpsc::sync_channel::<(u64, String, Vec<Source>)>(1);
        let (results, receiver) = mpsc::sync_channel(1);
        let generation = Arc::new(AtomicU64::new(0));
        let revision = generation.clone();
        std::thread::spawn(move || {
            while let Ok((id, query, sources)) = requests.recv() {
                let result = search(id, &query, &sources, &revision);
                if revision.load(Ordering::Relaxed) == id && results.send(result).is_err() {
                    break;
                }
            }
        });
        Self {
            sender,
            receiver,
            generation,
        }
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
    pub fn request(&self, query: String, sources: Vec<Source>) -> Option<u64> {
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.sender.try_send((id, query, sources)).ok().map(|_| id)
    }
    pub fn result(&self) -> Option<SearchResult> {
        let result = self.receiver.try_recv().ok()?;
        (result.generation == self.generation.load(Ordering::Relaxed)).then_some(result)
    }
}

pub fn sources(
    sessions: &[crate::sessions::Session],
    titles: impl Fn(&str) -> String,
    notes: Vec<(String, PathBuf)>,
) -> Vec<Source> {
    let mut sources = Vec::new();
    for session in sessions {
        if let Some(path) = &session.history_path {
            sources.push(Source {
                id: session.id.clone(),
                project: session.project_path.clone(),
                title: titles(&session.id),
                path: path.clone(),
                note: false,
            });
        }
    }
    for (id, path) in notes {
        let project = sessions
            .iter()
            .find(|session| session.id == id)
            .map(|session| session.project_path.clone())
            .unwrap_or_else(|| path.parent().unwrap_or(&path).to_path_buf());
        sources.push(Source {
            title: titles(&id),
            id,
            project,
            path,
            note: true,
        });
    }
    sources
}
fn searchable(value: &serde_json::Value) -> Option<String> {
    if value["type"] == "event_msg" {
        return crate::codex::message(value);
    }
    if !matches!(value["type"].as_str(), Some("user" | "assistant"))
        || value["isSidechain"].as_bool() == Some(true)
    {
        return None;
    }
    let content = &value["message"]["content"];
    if let Some(text) = content.as_str() {
        return Some(text.to_owned());
    }
    let text = content
        .as_array()?
        .iter()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(text)
}
fn entry(source: &Source, text: &str, query: &str, line: usize, start: u64) -> Option<Entry> {
    let lower = text.to_lowercase();
    let offset = lower.find(query)?;
    // Case folding may change byte lengths. Map via character position, never slice the original at a folded byte offset.
    let mut folded_bytes = 0;
    let position = text
        .chars()
        .take_while(|character| {
            let before = folded_bytes;
            folded_bytes += character.to_lowercase().map(char::len_utf8).sum::<usize>();
            before < offset
        })
        .count();
    let preview_start = position.saturating_sub(2000);
    let preview: String = text.chars().skip(preview_start).take(64000).collect();
    let preview_line = text
        .chars()
        .skip(preview_start)
        .take(position - preview_start)
        .filter(|character| *character == '\n')
        .count()
        + 1;
    let snippet: String = text
        .chars()
        .skip(position.saturating_sub(35))
        .take(150)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    Some(Entry {
        label: format!(
            "{} · {}:{} · {}",
            source.title,
            if source.note {
                "✎"
            } else {
                tr!("чат", "chat")
            },
            line,
            snippet
        ),
        target: Target::Search {
            id: source.id.clone(),
            project: source.project.clone(),
            text: preview,
            line: if source.note { line } else { preview_line },
            note: source.note.then(|| source.path.clone()),
            path: source.path.clone(),
            offset: start,
        },
    })
}
/// Hits kept per file, so that one long chat cannot crowd out the others.
pub const MAX_HITS: usize = 20;
const MAX_LINE: u64 = 1024 * 1024;
const TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Default)]
struct Found {
    entries: Vec<Entry>,
    skipped: usize,
}

// A cheap test on the raw record. It may keep a useless line, but never drops a match.
fn may_match(line: &str, query: &str) -> bool {
    if !["\"user\"", "\"assistant\"", "\"event_msg\""]
        .iter()
        .any(|kind| line.contains(kind))
    {
        return false;
    }
    // Escaped text differs from the query, so only the parser can decide.
    query.contains(|c: char| matches!(c, '"' | '\\') || c.is_control())
        || line.contains("\\u")
        || line.contains("\\/")
        || line.to_lowercase().contains(query)
}

fn search_source(source: &Source, query: &str, stop: &dyn Fn() -> bool) -> Found {
    let mut found = Found::default();
    let Ok(meta) = std::fs::symlink_metadata(&source.path) else {
        return found;
    };
    let file = match std::fs::File::open(&source.path) {
        Ok(file) if meta.is_file() => file,
        _ => {
            found.skipped += 1;
            return found;
        }
    };
    let mut reader = io::BufReader::new(file.take(meta.len()));
    let mut line = Vec::new();
    let mut index = 0;
    let mut next = 0;
    while found.entries.len() < MAX_HITS && !stop() {
        line.clear();
        // Bound even malformed JSONL records, without allocating a whole giant line.
        let size = reader
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line);
        if !size.is_ok_and(|size| size > 0) {
            break;
        }
        index += 1;
        let offset = next;
        next += line.len() as u64;
        if line.len() as u64 > MAX_LINE {
            found.skipped += 1;
            if line.last() != Some(&b'\n') {
                match reader.skip_until(b'\n') {
                    Ok(size) => next += size as u64,
                    Err(_) => break,
                }
            }
            continue;
        }
        let text = if source.note {
            Some(String::from_utf8_lossy(&line).into_owned())
        } else {
            std::str::from_utf8(&line)
                .ok()
                .filter(|line| may_match(line, query))
                .and_then(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .and_then(|value| searchable(&value))
        };
        if let Some(text) = text
            && let Some(mut entry) = entry(source, &text, query, index, offset)
        {
            // Only the first hit of a file is previewed; the others are just counted.
            if !found.entries.is_empty()
                && let Target::Search { text, .. } = &mut entry.target
            {
                *text = String::new();
            }
            found.entries.push(entry);
        }
    }
    found
}

/// Text around a hit and the position of the hit in it, in characters.
pub struct Context {
    pub text: String,
    pub hit: usize,
}
const AROUND: u64 = 256 * 1024;

/// Position of the query in the text, in characters, ignoring case.
fn find(text: &str, query: &str) -> usize {
    let query: Vec<char> = query.to_lowercase().chars().collect();
    let text: Vec<char> = text.chars().collect();
    (0..text.len())
        .find(|start| matches_at(&text, *start, &query).is_some())
        .unwrap_or(0)
}

/// Length of the match at `start`, in characters of the text; the query is in lower case.
pub fn matches_at(text: &[char], start: usize, query: &[char]) -> Option<usize> {
    let mut left = query;
    let mut end = start;
    while !left.is_empty() {
        for c in text.get(end)?.to_lowercase() {
            let (first, rest) = left.split_first()?;
            if *first != c {
                return None;
            }
            left = rest;
        }
        end += 1;
    }
    (end > start).then_some(end - start)
}

fn cut(text: &str, from: usize, count: usize) -> String {
    let total = text.chars().count();
    let part: String = text.chars().skip(from).take(count).collect();
    format!(
        "{}{part}{}",
        if from > 0 { "… " } else { "" },
        if from + count < total { " …" } else { "" }
    )
}

/// Reads the record at `offset` with its neighbours: messages of a chat or lines of a note.
pub fn context(
    path: &std::path::Path,
    offset: u64,
    note: bool,
    query: &str,
) -> io::Result<Context> {
    use std::io::Seek;
    let start = offset.saturating_sub(AROUND);
    let mut file = std::fs::File::open(path)?;
    file.seek(io::SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(offset - start + MAX_LINE + AROUND)
        .read_to_end(&mut bytes)?;
    let at = ((offset - start) as usize).min(bytes.len());
    let (before, after) = bytes.split_at(at);
    // The window may start inside a record.
    let before = match before.iter().position(|byte| *byte == b'\n') {
        Some(end) if start > 0 => &before[end + 1..],
        _ => before,
    };
    let clean = |text: String| -> String {
        text.chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect()
    };
    let changed = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            tr!(
                "файл изменился, повторите поиск",
                "the file has changed, search again"
            ),
        )
    };
    if note {
        let before = clean(String::from_utf8_lossy(before).into_owned());
        let after = clean(String::from_utf8_lossy(after).into_owned());
        let skipped = before.chars().count().saturating_sub(4000);
        let before = cut(&before, skipped, 4000);
        let hit = before.chars().count() + find(&after, query);
        return Ok(Context {
            text: before + &cut(&after, 0, 8000),
            hit,
        });
    }
    let message = |line: &[u8]| {
        let value = serde_json::from_slice::<serde_json::Value>(line).ok()?;
        let text = clean(searchable(&value)?);
        let user = value["type"] == "user"
            || crate::codex::event_kind(&value["payload"]) == Some("user_message");
        let who = if user {
            tr!("Вы", "You")
        } else {
            tr!("Агент", "Agent")
        };
        (!text.trim().is_empty()).then_some((who, text))
    };
    let mut lines = after.split(|byte| *byte == b'\n');
    let (who, found) = lines.next().and_then(message).ok_or_else(changed)?;
    let mut previous: Vec<_> = before
        .rsplit(|byte| *byte == b'\n')
        .filter_map(message)
        .take(3)
        .collect();
    previous.reverse();
    let mut text = String::new();
    for (who, message) in previous {
        text.push_str(&format!("{who}:\n{}\n\n", cut(&message, 0, 1000)));
    }
    let from = find(&found, query).saturating_sub(2000);
    text.push_str(&format!("{who}:\n"));
    let found = cut(&found, from, 8000);
    let hit = text.chars().count() + find(&found, query);
    text.push_str(&found);
    for (who, message) in lines.filter_map(message).take(3) {
        text.push_str(&format!("\n\n{who}:\n{}", cut(&message, 0, 1000)));
    }
    Ok(Context { text, hit })
}

fn search(generation: u64, query: &str, sources: &[Source], revision: &AtomicU64) -> SearchResult {
    search_within(generation, query, sources, revision, TIME_LIMIT)
}

fn search_within(
    generation: u64,
    query: &str,
    sources: &[Source],
    revision: &AtomicU64,
    time_limit: std::time::Duration,
) -> SearchResult {
    let mut result = SearchResult {
        generation,
        entries: Vec::new(),
        skipped: 0,
        limited: false,
    };
    let query = query.to_lowercase();
    if query.trim().is_empty() {
        return result;
    }
    let started = std::time::Instant::now();
    let expired = AtomicBool::new(false);
    let stop = || {
        if started.elapsed() > time_limit {
            expired.store(true, Ordering::Relaxed);
            return true;
        }
        revision.load(Ordering::Relaxed) != generation
    };
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, |count| count.get() / 2)
        .clamp(1, 4);
    let mut found: Vec<(usize, Found)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut found = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(source) = sources.get(index) else {
                            break;
                        };
                        if stop() {
                            break;
                        }
                        found.push((index, search_source(source, &query, &stop)));
                    }
                    found
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    });
    // The order of sources decides which hit is shown for a chat.
    found.sort_by_key(|(index, _)| *index);
    for (_, found) in found {
        result.entries.extend(found.entries);
        result.skipped += found.skipped;
    }
    result.limited = expired.into_inner();
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_uses_the_same_duplicate_transcript_as_sidebar() {
        let root =
            std::env::temp_dir().join(format!("cct-duplicate-search-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("old")).unwrap();
        std::fs::create_dir_all(root.join("new")).unwrap();
        let old = root.join("old/id.jsonl");
        let new = root.join("new/id.jsonl");
        for (path, title, timestamp) in [(&old, "old transcript", 1), (&new, "new transcript", 2)] {
            let metadata =
                serde_json::json!({"sessionId":"id","cwd":root.to_string_lossy(),"aiTitle":title});
            let message = serde_json::json!({"type":"assistant","message":{"content":title}});
            std::fs::write(path, format!("{metadata}\n{message}\n")).unwrap();
            std::fs::File::open(path)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(
                    std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(timestamp),
                ))
                .unwrap();
        }
        let scanned =
            crate::sessions::scan_history(&root, &std::collections::HashMap::new()).unwrap();
        assert_eq!(scanned.sessions.len(), 1);
        assert_eq!(scanned.sessions[0].history_path.as_ref(), Some(&new));
        let sources = sources(&scanned.sessions, |_| "Current title".into(), Vec::new());
        assert!(
            search(1, "old transcript", &sources, &AtomicU64::new(1))
                .entries
                .is_empty()
        );
        assert_eq!(
            search(1, "new transcript", &sources, &AtomicU64::new(1))
                .entries
                .len(),
            1
        );
        std::fs::remove_file(old).unwrap();
        std::fs::remove_file(new).unwrap();
        std::fs::remove_dir(root.join("old")).unwrap();
        std::fs::remove_dir(root.join("new")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn context_shows_neighbours_of_the_hit() {
        let root = std::env::temp_dir().join(format!("cct-context-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let chat = root.join("id.jsonl");
        let row = |kind: &str, text: &str| {
            serde_json::json!({"type":kind,"message":{"content":text}}).to_string() + "\n"
        };
        let mut log = row("user", "far away");
        // Longer than the window before the hit.
        log.push_str(&row("assistant", &"x".repeat(AROUND as usize)));
        log.push_str(&row("user", "вопрос"));
        log.push_str("{\"type\":\"progress\"}\n");
        log.push_str(&row(
            "assistant",
            &format!("{}Иголка\nend", "я ".repeat(3000)),
        ));
        log.push_str(&row("user", "спасибо"));
        std::fs::write(&chat, log).unwrap();
        let note = root.join("id.md");
        std::fs::write(&note, "# Title\nline\nиголка here\nlast\n").unwrap();
        for (path, note) in [(&chat, false), (&note, true)] {
            let source = Source {
                id: "id".into(),
                project: root.clone(),
                title: "Chat".into(),
                path: path.clone(),
                note,
            };
            let entries = search(1, "ИГОЛКА", &[source], &AtomicU64::new(1)).entries;
            let [
                Entry {
                    target: Target::Search { path, offset, .. },
                    ..
                },
            ] = &entries[..]
            else {
                panic!("one hit expected");
            };
            let context = context(path, *offset, note, "ИГОЛКА").unwrap();
            let hit: String = context.text.chars().skip(context.hit).take(6).collect();
            assert_eq!(hit.to_lowercase(), "иголка");
            if note {
                assert!(context.text.starts_with("# Title") && context.text.contains("last"));
            } else {
                assert!(context.text.starts_with("Вы:\nвопрос\n\nАгент:\n… "));
                assert!(context.text.ends_with("Вы:\nспасибо"));
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn worker_rejects_old_results_after_new_query_or_cancel() {
        let (sender, requests) = mpsc::sync_channel(1);
        let (results, receiver) = mpsc::sync_channel(1);
        let worker = SearchWorker {
            sender,
            receiver,
            generation: Arc::new(AtomicU64::new(0)),
        };
        let first = worker.request("old".into(), Vec::new()).unwrap();
        requests.recv().unwrap();
        let second = worker.request("new".into(), Vec::new()).unwrap();
        requests.recv().unwrap();
        let result = |generation| SearchResult {
            generation,
            entries: Vec::new(),
            skipped: 0,
            limited: false,
        };
        results.send(result(first)).unwrap();
        assert!(worker.result().is_none());
        results.send(result(second)).unwrap();
        assert_eq!(worker.result().unwrap().generation, second);
        worker.cancel();
        results.send(result(second)).unwrap();
        assert!(worker.result().is_none());
    }
    #[test]
    fn bounded_saved_history_and_markdown_search() {
        let root = std::env::temp_dir().join(format!("cct-search-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("history/project")).unwrap();
        let transcript = root.join("history/project/id.jsonl");
        std::fs::write(&transcript,concat!(r#"{"type":"assistant","message":{"content":"needle reply"}}"#,"\n",r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"hidden needle"}]}}"#,"\n")).unwrap();
        let note = root.join("id.md");
        std::fs::write(&note, "# Notes\nneedle note\n").unwrap();
        let sources = vec![
            Source {
                id: "id".into(),
                project: root.clone(),
                title: "Chat".into(),
                path: transcript.clone(),
                note: false,
            },
            Source {
                id: "id".into(),
                project: root.clone(),
                title: "Chat".into(),
                path: note.clone(),
                note: true,
            },
        ];
        let revision = AtomicU64::new(1);
        let result = search(1, "needle", &sources, &revision);
        assert_eq!(result.entries.len(), 2);
        assert!(matches!(
            result.entries[1].target,
            Target::Search { line: 2, .. }
        ));
        assert!(search(0, "needle", &sources, &revision).entries.is_empty());
        std::fs::remove_file(transcript).unwrap();
        std::fs::remove_file(note).unwrap();
        std::fs::remove_dir(root.join("history/project")).unwrap();
        std::fs::remove_dir(root.join("history")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    fn chat_source(root: &std::path::Path, id: &str, lines: &[String]) -> Source {
        let path = root.join(format!("{id}.jsonl"));
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        Source {
            id: id.into(),
            project: root.into(),
            title: id.into(),
            path,
            note: false,
        }
    }
    fn message(text: &str) -> String {
        serde_json::json!({"type":"assistant","message":{"content":text}}).to_string()
    }
    #[test]
    fn long_line_and_frequent_hits_do_not_hide_other_matches() {
        let root = std::env::temp_dir().join(format!("cct-search-long-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let limit = MAX_LINE as usize;
        let mut sources = vec![
            chat_source(&root, "noisy", &vec![message("needle"); 300]),
            chat_source(
                &root,
                "long",
                &["x".repeat(limit * 2), "y".repeat(limit), message("needle")],
            ),
            // Over 32 MiB: such chats used to be skipped as a whole.
            chat_source(&root, "big", &{
                let mut lines = vec![message(&"z".repeat(limit / 2)); 66];
                lines.push(message("Needle"));
                lines
            }),
        ];
        for i in 0..30 {
            sources.push(chat_source(&root, &format!("c{i}"), &[message("needle")]));
        }
        let revision = AtomicU64::new(1);
        let minute = std::time::Duration::from_secs(60);
        let result = search_within(1, "needle", &sources, &revision, minute);
        let ids: Vec<_> = result
            .entries
            .iter()
            .map(|entry| match &entry.target {
                Target::Search { id, .. } => id.as_str(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(ids.iter().filter(|id| **id == "noisy").count(), MAX_HITS);
        assert_eq!(ids[MAX_HITS..MAX_HITS + 3], ["long", "big", "c0"]);
        assert_eq!(ids.len(), MAX_HITS + 32);
        assert_eq!(result.skipped, 2);
        assert!(!result.limited);
        let result = search_within(1, "needle", &sources, &revision, Default::default());
        assert!(result.limited && result.entries.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn raw_line_filter_never_drops_a_match() {
        let escaped = r#"{"type":"assistant","message":{"content":"\u041f\u0440\u0438\u0432\u0435\u0442 a\/b"}}"#;
        for (line, query) in [
            (message("Привет МИР"), "мир"),
            (message("say \"hi\""), "\"hi\""),
            (message("C:\\dir"), "c:\\dir"),
            (message("a\tb"), "a\tb"),
            (escaped.to_owned(), "привет"),
            (escaped.to_owned(), "a/b"),
        ] {
            assert!(may_match(&line, query), "{line} {query}");
            let text = searchable(&serde_json::from_str(&line).unwrap()).unwrap();
            assert!(text.to_lowercase().contains(query));
        }
        assert!(!may_match(&message("abc"), "z"));
        assert!(!may_match(r#"{"type":"attachment","text":"abc"}"#, "abc"));
    }
    #[test]
    fn messages_exclude_tools_and_sidechains() {
        let value = serde_json::json!({"type":"assistant","message":{"content":[{"type":"text","text":"Ответ"},{"type":"tool_use","input":{"secret":"needle"}}]}});
        assert_eq!(searchable(&value), Some("Ответ".into()));
        assert!(searchable(&serde_json::json!({"type":"user","isSidechain":true,"message":{"content":"secret"}})).is_none());
    }
    #[test]
    fn snippets_unicode_and_limits() {
        let source = Source {
            id: "id".into(),
            title: "Title".into(),
            project: PathBuf::new(),
            path: PathBuf::new(),
            note: false,
        };
        assert!(
            entry(&source, "Привет İ мир", "мир", 1, 0)
                .unwrap()
                .label
                .contains("Привет")
        );
        assert!(entry(&source, "abc", "z", 1, 0).is_none());
    }
}
