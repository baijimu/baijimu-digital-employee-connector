use crate::*;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::worktrees::Scope;
pub(crate) fn handle_invoke(
    path: &str,
    body: &Value,
    client: &CodexClient,
    scope: &Scope<'_>,
) -> Result<Value, HttpError> {
    match path {
        "/invoke/status" => Ok(client.status()),
        "/invoke/listThreads" | "/invoke/listSessions" => list_threads(body, client, scope),
        "/invoke/listProjects" => list_projects(body, client, scope),
        "/invoke/searchThreads" => {
            if string_field(body, "searchTerm").is_none()
                && body
                    .pointer("/params/searchTerm")
                    .and_then(Value::as_str)
                    .is_none()
            {
                return Err(HttpError::new(400, "searchTerm is required"));
            }
            let params = merge_params(
                body,
                &[
                    "cursor",
                    "limit",
                    "sortKey",
                    "sortDirection",
                    "sourceKinds",
                    "archived",
                    "searchTerm",
                ],
            );
            Ok(json!({
                "result": request_unique_threads(client,scope, "thread/search", params, timeout_ms(body))?
            }))
        }
        "/invoke/readThread" => {
            let Some(thread_id) = string_field(body, "threadId").or_else(|| {
                body.pointer("/params/threadId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            }) else {
                return Err(HttpError::new(400, "threadId is required"));
            };
            let mut params = merge_params(body, &["threadId", "includeTurns"]);
            params["threadId"] = Value::String(thread_id);
            Ok(json!({"result": client.request("thread/read", params, timeout_ms(body))?}))
        }
        "/invoke/setThreadReadState" => {
            let Some(thread_id) = string_param(body, "threadId") else {
                return Err(HttpError::new(400, "threadId is required"));
            };
            let Some(has_unread_turn) = body
                .get("hasUnreadTurn")
                .or_else(|| body.pointer("/params/hasUnreadTurn"))
                .and_then(Value::as_bool)
            else {
                return Err(HttpError::new(400, "hasUnreadTurn is required"));
            };
            let mut observed_updated_at = body
                .get("observedUpdatedAt")
                .or_else(|| body.pointer("/params/observedUpdatedAt"))
                .cloned();
            if observed_updated_at.is_none() {
                let result = client.request(
                    "thread/read",
                    json!({"threadId": thread_id, "includeTurns": false}),
                    timeout_ms(body),
                )?;
                observed_updated_at = result.pointer("/thread/updatedAt").cloned();
            }
            client.refresh_active_home();
            let result = thread_state::set_thread_read_state(
                client.state_dir(),
                &client.active_codex_home(),
                &thread_id,
                has_unread_turn,
                observed_updated_at,
            )
            .map_err(HttpError::internal)?;
            Ok(json!({"result": result}))
        }
        "/invoke/listThreadTurns" => list_thread_turns(body, client),
        "/invoke/listApps" => {
            let params = merge_params(body, &["cursor", "limit", "threadId", "forceRefetch"]);
            Ok(json!({"result": client.request("app/list", params, timeout_ms(body))?}))
        }
        "/invoke/startThread" => {
            let mut params = merge_params(body, &[]);
            crate::history::configure_new_thread(&mut params)?;
            if let Some(model) = body.get("model").cloned() {
                params["model"] = model;
            }
            if let Some(cwd) = body.get("cwd").cloned() {
                params["cwd"] = cwd;
            }
            Ok(json!({"result": client.request("thread/start", params, timeout_ms(body))?}))
        }
        "/invoke/resumeThread" => {
            let Some(thread_id) = string_field(body, "threadId") else {
                return Err(HttpError::new(400, "threadId is required"));
            };
            let mut params = merge_params(body, &[]);
            params["threadId"] = Value::String(thread_id);
            for key in ["excludeTurns", "initialTurnsPage"] {
                if let Some(value) = body.get(key).cloned() {
                    params[key] = value;
                }
            }
            Ok(json!({"result": client.request("thread/resume", params, timeout_ms(body))?}))
        }
        "/invoke/startTurn" => {
            let Some(thread_id) = string_field(body, "threadId") else {
                return Err(HttpError::new(400, "threadId is required"));
            };
            let Some(input) = body.get("input").cloned() else {
                return Err(HttpError::new(400, "input is required"));
            };
            let mut params = merge_params(body, &[]);
            params["threadId"] = Value::String(thread_id);
            params["input"] = normalize_input(input);
            if let Some(model) = body.get("model").cloned() {
                params["model"] = model;
            }
            if let Some(cwd) = body.get("cwd").cloned() {
                params["cwd"] = cwd;
            }
            Ok(json!({
                "result": client.request("turn/start", params, timeout_ms(body))?,
                "recentEvents": client.recent_events(scope.workspace,&json!({"limit": 50})),
            }))
        }
        "/invoke/steerTurn" => {
            let Some(input) = body.get("input").cloned() else {
                return Err(HttpError::new(400, "input is required"));
            };
            let mut params = merge_params(body, &["threadId", "turnId"]);
            let turn = params
                .as_object_mut()
                .and_then(|map| map.remove("turnId"))
                .ok_or_else(|| HttpError::new(400, "turnId required"))?;
            params["expectedTurnId"] = turn;
            params["input"] = normalize_input(input);
            Ok(json!({
                "result": client.request("turn/steer", params, timeout_ms(body))?,
                "recentEvents": client.recent_events(scope.workspace,&json!({"limit": 50})),
            }))
        }
        "/invoke/interruptTurn" => {
            let mut params = merge_params(body, &[]);
            for key in ["threadId", "turnId"] {
                if let Some(value) = body.get(key).cloned() {
                    params[key] = value;
                }
            }
            Ok(json!({
                "result": client.request("turn/interrupt", params, timeout_ms(body))?,
                "recentEvents": client.recent_events(scope.workspace,&json!({"limit": 50})),
            }))
        }
        "/invoke/respondToRequest" => {
            let reply = serde_json::from_value(body.clone())
                .map_err(|_| HttpError::new(400, "invalid server request response"))?;
            Ok(json!({"result":client.respond_to_server_request(reply)?}))
        }
        "/invoke/pendingRequests" => {
            let thread = string_field(body, "threadId")
                .ok_or_else(|| HttpError::new(400, "threadId required"))?;
            Ok(json!({"result":client.pending_server_requests(&thread)?}))
        }
        "/invoke/recentEvents" => Ok(client.recent_events(scope.workspace, body)),
        _ => Err(HttpError::new(404, format!("unknown invoke path: {path}"))),
    }
}

fn list_threads(body: &Value, client: &CodexClient, scope: &Scope<'_>) -> Result<Value, HttpError> {
    let mut params = merge_params(
        body,
        &[
            "cursor",
            "limit",
            "sortKey",
            "sortDirection",
            "modelProviders",
            "sourceKinds",
            "archived",
            "cwd",
            "useStateDbOnly",
            "searchTerm",
        ],
    );
    if params.get("sortKey").is_none() {
        params["sortKey"] = Value::String(DEFAULT_THREAD_SORT_KEY.to_string());
    }
    if params.get("sortDirection").is_none() {
        params["sortDirection"] = Value::String(DEFAULT_THREAD_SORT_DIRECTION.to_string());
    }
    let mut result =
        request_unique_threads(client, scope, "thread/list", params, timeout_ms(body))?;
    if let Some(data) = result.get_mut("data").and_then(Value::as_array_mut) {
        client.refresh_active_home();
        thread_state::enrich_thread_list(client.state_dir(), &client.active_codex_home(), data)
            .map_err(HttpError::internal)?;
    }
    Ok(json!({"result": result}))
}

fn list_thread_turns(body: &Value, client: &CodexClient) -> Result<Value, HttpError> {
    let Some(thread_id) = string_field(body, "threadId").or_else(|| {
        body.pointer("/params/threadId")
            .and_then(Value::as_str)
            .map(str::to_string)
    }) else {
        return Ok(json!({"result": {"data": [], "nextCursor": null, "backwardsCursor": null}}));
    };
    let mut params = merge_params(
        body,
        &["threadId", "cursor", "limit", "sortDirection", "itemsView"],
    );
    params["threadId"] = Value::String(thread_id.clone());
    crate::history::list_turns(&thread_id, params, |params| {
        client.request("thread/turns/list", params, timeout_ms(body))
    })
}

fn list_projects(
    body: &Value,
    client: &CodexClient,
    scope: &Scope<'_>,
) -> Result<Value, HttpError> {
    let mut projects = Map::new();
    upsert_project(&mut projects, scope.source()?, "employee", Map::new());
    read_thread_projects(body, client, scope, &mut projects)?;
    let search_term = string_param(body, "searchTerm")
        .unwrap_or_default()
        .to_lowercase();
    let exists_only = bool_param(body, "existsOnly", false);
    let items = projects
        .into_values()
        .filter(|project| {
            if exists_only && project.get("exists").and_then(Value::as_bool) != Some(true) {
                return false;
            }
            if search_term.is_empty() {
                return true;
            }
            project
                .get("title")
                .and_then(Value::as_str)
                .is_some_and(|value| value.to_lowercase().contains(&search_term))
                || project
                    .get("path")
                    .and_then(Value::as_str)
                    .is_some_and(|value| value.to_lowercase().contains(&search_term))
        })
        .collect::<Vec<_>>();
    let total = items.len();
    let cursor = usize_param(body, "cursor", 0);
    let limit = usize_param(body, "limit", DEFAULT_PROJECT_LIMIT).clamp(1, 500);
    let page = items
        .into_iter()
        .skip(cursor)
        .take(limit)
        .collect::<Vec<_>>();
    let next_cursor = if cursor + limit < total {
        Value::String((cursor + limit).to_string())
    } else {
        Value::Null
    };
    Ok(
        json!({"result": {"projects": page, "items": page, "total": total, "nextCursor": next_cursor}}),
    )
}

fn read_thread_projects(
    body: &Value,
    client: &CodexClient,
    scope: &Scope<'_>,
    projects: &mut Map<String, Value>,
) -> Result<(), HttpError> {
    if !bool_param(body, "includeThreadStats", true) {
        return Ok(());
    }
    let mut cursor = body
        .get("threadCursor")
        .or_else(|| body.pointer("/params/threadCursor"))
        .cloned()
        .unwrap_or(Value::Null);
    let max_pages =
        usize_param(body, "maxThreadPages", DEFAULT_PROJECT_THREAD_MAX_PAGES).clamp(1, 500);
    let limit =
        usize_param(body, "threadPageLimit", DEFAULT_PROJECT_THREAD_PAGE_LIMIT).clamp(1, 100);
    let mut unique_threads = Vec::new();
    let mut thread_indexes = HashMap::new();
    for _ in 0..max_pages {
        let mut params = json!({
            "cursor": cursor,
            "limit": limit,
            "sortKey": string_param(body, "sortKey").unwrap_or_else(|| DEFAULT_THREAD_SORT_KEY.to_string()),
            "sortDirection": string_param(body, "sortDirection").unwrap_or_else(|| DEFAULT_THREAD_SORT_DIRECTION.to_string()),
        });
        for key in ["archived", "useStateDbOnly"] {
            if let Some(value) = body
                .get(key)
                .or_else(|| body.pointer(&format!("/params/{key}")))
                .cloned()
            {
                params[key] = value;
            }
        }
        let result = client.request("thread/list", params, timeout_ms(body))?;
        let mut threads = result
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(normalize_thread_list_item)
            .collect::<Vec<_>>();
        let page_was_empty = threads.is_empty();
        threads.retain(|t| logical_thread_id(t).is_some_and(|id| scope.owns(id)));
        merge_unique_threads(&mut unique_threads, &mut thread_indexes, threads);
        cursor = result.get("nextCursor").cloned().unwrap_or(Value::Null);
        if cursor.is_null() || page_was_empty {
            break;
        }
    }
    for thread in &unique_threads {
        let project = upsert_project(projects, scope.source()?, "threads", Map::new());
        project["sessionCount"] = json!(project["sessionCount"].as_u64().unwrap_or_default() + 1);
        if let Some(timestamp) = thread_timestamp(thread) {
            if project["lastActiveAt"].is_null() {
                project["lastActiveAt"] = timestamp;
            }
        }
    }
    Ok(())
}

fn merge_params(body: &Value, keys: &[&str]) -> Value {
    let mut map = body
        .get("params")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for key in keys {
        if let Some(value) = body.get(*key).cloned() {
            map.insert((*key).to_string(), value);
        }
    }
    Value::Object(map)
}

fn normalize_input(input: Value) -> Value {
    match input {
        Value::String(text) => json!([{"type": "text", "text": text}]),
        other => other,
    }
}

fn normalize_thread_list_item(item: Value) -> Value {
    let Some(thread) = item.get("thread").and_then(Value::as_object) else {
        return item;
    };
    let mut map = item.as_object().cloned().unwrap_or_default();
    for (key, value) in thread {
        map.insert(key.clone(), value.clone());
    }
    Value::Object(map)
}

fn request_unique_threads(
    client: &CodexClient,
    scope: &Scope<'_>,
    method: &str,
    params: Value,
    request_timeout_ms: Option<u64>,
) -> Result<Value, HttpError> {
    let requested_limit = params
        .get("limit")
        .and_then(Value::as_u64)
        .map(|value| value.clamp(1, 100) as usize);
    let mut cursor = params.get("cursor").cloned().unwrap_or(Value::Null);
    let mut visited_cursors = HashSet::new();
    if !cursor.is_null() {
        visited_cursors.insert(cursor.to_string());
    }

    let mut result: Option<Value> = None;
    let mut threads = Vec::new();
    let mut thread_indexes = HashMap::new();
    let mut next_cursor = Value::Null;

    for _ in 0..MAX_THREAD_LIST_PAGES {
        let mut page_params = params.clone();
        if let Some(map) = page_params.as_object_mut() {
            if cursor.is_null() {
                map.remove("cursor");
            } else {
                map.insert("cursor".to_string(), cursor.clone());
            }
            if let Some(limit) = requested_limit {
                let remaining = limit.saturating_sub(threads.len());
                if remaining == 0 {
                    break;
                }
                map.insert("limit".to_string(), Value::from(remaining));
            }
        }

        let page = client.request(method, page_params, request_timeout_ms)?;
        let mut page_threads = page
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(normalize_thread_list_item)
            .collect::<Vec<_>>();
        let page_was_empty = page_threads.is_empty();
        page_threads.retain(|t| logical_thread_id(t).is_some_and(|id| scope.owns(id)));
        merge_unique_threads(&mut threads, &mut thread_indexes, page_threads);
        next_cursor = page.get("nextCursor").cloned().unwrap_or(Value::Null);

        if result.is_none() {
            result = Some(page);
        }
        if (requested_limit.is_none() && !threads.is_empty())
            || requested_limit.is_some_and(|limit| threads.len() >= limit)
            || next_cursor.is_null()
            || page_was_empty
        {
            break;
        }

        let cursor_key = next_cursor.to_string();
        if !visited_cursors.insert(cursor_key) {
            break;
        }
        cursor = next_cursor.clone();
    }

    let mut result = result.unwrap_or_else(|| json!({"data": [], "nextCursor": null}));
    if let Some(map) = result.as_object_mut() {
        map.insert("data".to_string(), Value::Array(threads));
        map.insert("nextCursor".to_string(), next_cursor);
    }
    Ok(result)
}

fn merge_unique_threads(
    threads: &mut Vec<Value>,
    thread_indexes: &mut HashMap<String, usize>,
    incoming: Vec<Value>,
) {
    for thread in incoming {
        let Some(thread_id) = logical_thread_id(&thread).map(str::to_string) else {
            threads.push(thread);
            continue;
        };
        if let Some(index) = thread_indexes.get(&thread_id).copied() {
            threads[index] = merge_thread_projections(threads[index].clone(), thread);
        } else {
            thread_indexes.insert(thread_id, threads.len());
            threads.push(thread);
        }
    }
}

fn logical_thread_id(thread: &Value) -> Option<&str> {
    ["threadId", "sessionId", "id"]
        .into_iter()
        .find_map(|key| thread.get(key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn merge_thread_projections(existing: Value, incoming: Value) -> Value {
    let incoming_is_preferred = compare_thread_projections(&incoming, &existing).is_gt();
    let (preferred, fallback) = if incoming_is_preferred {
        (incoming, existing)
    } else {
        (existing, incoming)
    };
    let Some(mut preferred_map) = preferred.as_object().cloned() else {
        return preferred;
    };
    if let Some(fallback_map) = fallback.as_object() {
        for (key, value) in fallback_map {
            let should_fill = preferred_map.get(key).is_none_or(value_is_missing);
            if should_fill && !value_is_missing(value) {
                preferred_map.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(preferred_map)
}

fn compare_thread_projections(left: &Value, right: &Value) -> Ordering {
    thread_is_live(left)
        .cmp(&thread_is_live(right))
        .then_with(|| compare_thread_recency(left, right))
}

fn thread_is_live(thread: &Value) -> bool {
    if let Some(availability) = thread
        .get("runtimeStatusAvailability")
        .and_then(Value::as_str)
    {
        return availability == "live";
    }
    match thread.get("status") {
        Some(Value::Object(status)) => status
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|value| value != "notLoaded"),
        Some(Value::String(status)) => !status.is_empty() && status != "notLoaded",
        _ => false,
    }
}

fn compare_thread_recency(left: &Value, right: &Value) -> Ordering {
    let left = thread_timestamp(left);
    let right = thread_timestamp(right);
    match (left.as_ref(), right.as_ref()) {
        (Some(Value::Number(left)), Some(Value::Number(right))) => left
            .as_f64()
            .and_then(|left| right.as_f64().and_then(|right| left.partial_cmp(&right)))
            .unwrap_or(Ordering::Equal),
        (Some(Value::String(left)), Some(Value::String(right))) => left.cmp(right),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        _ => Ordering::Equal,
    }
}

fn value_is_missing(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(value) => value.trim().is_empty(),
        _ => false,
    }
}

fn string_field(body: &Value, key: &str) -> Option<String> {
    body.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn timeout_ms(body: &Value) -> Option<u64> {
    body.get("timeoutMs").and_then(Value::as_u64)
}

fn string_param(body: &Value, key: &str) -> Option<String> {
    body.get(key)
        .or_else(|| body.pointer(&format!("/params/{key}")))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn bool_param(body: &Value, key: &str, default: bool) -> bool {
    body.get(key)
        .or_else(|| body.pointer(&format!("/params/{key}")))
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

fn usize_param(body: &Value, key: &str, default: usize) -> usize {
    body.get(key)
        .or_else(|| body.pointer(&format!("/params/{key}")))
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(default)
}

fn upsert_project<'a>(
    projects: &'a mut Map<String, Value>,
    path: &str,
    source: &str,
    fields: Map<String, Value>,
) -> &'a mut Value {
    let title = Path::new(path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(path)
        .to_string();
    let project = projects.entry(path.to_string()).or_insert_with(|| {
        json!({
            "id": path,
            "path": path,
            "cwd": path,
            "title": title,
            "exists": Path::new(path).exists(),
            "pinned": false,
            "active": false,
            "trustLevel": null,
            "projectId": null,
            "projectName": null,
            "rootPaths": [path],
            "sessionCount": 0,
            "lastActiveAt": null,
            "gitBranch": null,
            "gitOriginUrl": null,
            "sources": [],
        })
    });
    if let Some(sources) = project.get_mut("sources").and_then(Value::as_array_mut) {
        if !sources.iter().any(|value| value.as_str() == Some(source)) {
            sources.push(Value::String(source.to_string()));
        }
    }
    if let Some(map) = project.as_object_mut() {
        for (key, value) in fields {
            map.insert(key, value);
        }
    }
    project
}

fn thread_timestamp(thread: &Value) -> Option<Value> {
    for key in [
        "recencyAt",
        "recency_at",
        "updatedAt",
        "updated_at",
        "createdAt",
        "created_at",
    ] {
        if let Some(value) = thread.get(key).cloned() {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_rollout_segments_by_stable_thread_id() {
        let mut threads = Vec::new();
        let mut indexes = HashMap::new();
        merge_unique_threads(
            &mut threads,
            &mut indexes,
            vec![
                json!({
                    "id": "thread-1",
                    "title": "older rollout",
                    "updatedAt": "2026-09-01T11:30:16Z",
                    "rolloutPath": "/old.jsonl"
                }),
                json!({
                    "id": "thread-1",
                    "title": "new rollout",
                    "updatedAt": "2026-09-01T19:57:48Z",
                    "rolloutPath": "/new.jsonl"
                }),
                json!({"id": "thread-2", "updatedAt": "2026-09-01T18:00:00Z"}),
            ],
        );

        assert_eq!(threads.len(), 2);
        assert_eq!(threads[0]["title"], "new rollout");
        assert_eq!(threads[0]["rolloutPath"], "/new.jsonl");
    }

    #[test]
    fn prefers_live_projection_and_fills_missing_metadata() {
        let merged = merge_thread_projections(
            json!({
                "id": "thread-1",
                "title": "history",
                "cwd": "/project",
                "updatedAt": 20,
                "status": {"type": "notLoaded"}
            }),
            json!({
                "id": "thread-1",
                "title": "live",
                "cwd": null,
                "updatedAt": 10,
                "status": {"type": "active"}
            }),
        );

        assert_eq!(merged["title"], "live");
        assert_eq!(merged["cwd"], "/project");
        assert_eq!(merged["status"]["type"], "active");
    }

    #[test]
    fn keeps_records_without_a_stable_id() {
        let mut threads = Vec::new();
        let mut indexes = HashMap::new();
        merge_unique_threads(
            &mut threads,
            &mut indexes,
            vec![json!({"title": "one"}), json!({"title": "two"})],
        );
        assert_eq!(threads.len(), 2);
    }
}
