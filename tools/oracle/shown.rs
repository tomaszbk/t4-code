//! La barra lateral con la forma que escribe `official.ts`, para comparar. La usan la prueba de
//! `t3-state` y `t4-list`.

use std::sync::Arc;

use serde_json::{Value, json};
use t3_state::sidebar::{Link, Row, Sidebar, Status};

fn status(status: Status) -> &'static str {
    match status {
        Status::Connecting => "connecting",
        Status::Reconnecting => "reconnecting",
        Status::Offline => "offline",
        Status::Approval => "approval",
        Status::Input => "input",
        Status::Action => "action",
        Status::Request => "request",
        Status::Preparing => "preparing",
        Status::Working => "working",
        Status::Waiting => "waiting",
        Status::Failed => "failed",
        Status::Limited => "limited",
        Status::Ready => "ready",
    }
}

fn row(row: &Row, servers: &[Arc<str>]) -> Value {
    let server = servers.iter().position(|id| *id == row.key.environment);
    let flags = u8::from(row.unread) + 2 * u8::from(row.woke) + 4 * u8::from(row.recede);
    let join = |links: &[Link], text: fn(&Link) -> &str| {
        links.iter().map(text).collect::<Vec<_>>().join(" ")
    };
    json!([
        server,
        row.key.thread,
        status(row.status),
        flags,
        row.at,
        row.working_since,
        row.group,
        row.providers.join(","),
        join(&row.pull_requests, |link| &link.url),
        join(&row.issues, |link| &link.label),
        row.snoozed_until,
        row.title,
    ])
}

pub fn shown(sidebar: &Sidebar, servers: &[Arc<str>]) -> Vec<Value> {
    let shelves = sidebar.shelves.iter();
    shelves
        .map(|shelf| shelf.rows.iter().map(|r| row(r, servers)).collect())
        .collect()
}
