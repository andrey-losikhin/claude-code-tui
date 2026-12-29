//! Open chats grouped by project and z-flow task.
use crate::{app::App, events::Status, pty::OpenSession};
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub enum Row {
    Project {
        name: String,
        chats: usize,
        waiting: usize,
    },
    /// `None` heads the chats without a task.
    Task(Option<String>),
    /// Index of the chat and whether it stands under a task heading.
    Chat(usize, bool),
}

/// A background chat with an unread reply or a permission request.
pub fn waiting(app: &App, chat: &OpenSession) -> bool {
    !chat.active
        && (app.activity.unread.contains(&chat.id)
            || app.activity.states.get(&chat.id) == Some(&Status::Permission))
}

fn task(app: &App, id: &str) -> Option<String> {
    app.sessions
        .iter()
        .find(|session| session.id == id)?
        .flow
        .clone()
}

fn first_seen<T: PartialEq>(seen: &mut Vec<T>, item: T) -> usize {
    seen.iter()
        .position(|known| *known == item)
        .unwrap_or_else(|| {
            seen.push(item);
            seen.len() - 1
        })
}

/// Chat IDs with projects and tasks kept together in the order they were opened.
/// Chats without a task end their project.
pub fn order(app: &App, open: &[OpenSession]) -> Vec<String> {
    let mut projects = Vec::new();
    let mut tasks = Vec::new();
    let mut keyed: Vec<_> = open
        .iter()
        .map(|chat| {
            let project = first_seen(&mut projects, &chat.project_path);
            let task = task(app, &chat.id)
                .map_or(usize::MAX, |slug| first_seen(&mut tasks, (project, slug)));
            ((project, task), chat.id.clone())
        })
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, id)| id).collect()
}

/// Rows of the list for chats in `order`. Chats of a single project need no headings.
pub fn rows(app: &App, open: &[OpenSession]) -> Vec<Row> {
    let groups: Vec<&[OpenSession]> = open
        .chunk_by(|a, b| a.project_path == b.project_path)
        .collect();
    if groups.len() < 2 {
        return (0..open.len()).map(|i| Row::Chat(i, false)).collect();
    }
    let paths: Vec<_> = groups
        .iter()
        .map(|chats| chats[0].project_path.as_path())
        .collect();
    let mut rows = Vec::new();
    let mut index = 0;
    for chats in &groups {
        rows.push(Row::Project {
            name: heading(&chats[0].project_path, &paths),
            chats: chats.len(),
            waiting: chats.iter().filter(|chat| waiting(app, chat)).count(),
        });
        let tasks: Vec<_> = chats.iter().map(|chat| task(app, &chat.id)).collect();
        let by_task = tasks.iter().any(Option::is_some);
        for (position, task) in tasks.iter().enumerate() {
            if by_task && (position == 0 || tasks[position - 1] != *task) {
                rows.push(Row::Task(task.clone()));
            }
            rows.push(Row::Chat(index, by_task));
            index += 1;
        }
    }
    rows
}

/// The project name, with its parent folder when another open project is named the same.
fn heading(path: &Path, open: &[&Path]) -> String {
    let name = crate::ui::project_name(path);
    let repeated = open
        .iter()
        .any(|other| *other != path && crate::ui::project_name(other) == name);
    match path.parent() {
        Some(parent) if repeated => {
            format!("{name} ({})", crate::ui::project_name(parent))
        }
        _ => name,
    }
}
