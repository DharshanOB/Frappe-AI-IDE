//! Built-in JSON-RPC 2.0 stdio MCP server exposing Frappe Studio benches, sites,
//! apps, DocTypes, environment health, and debugger setup to ACP/AI agents.

use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};

use crate::bench_discovery::{DiscoverBenchesOptions, discover_benches, inspect_bench};
use crate::bench_runner::list_site_apps;
use crate::debugger_config::generate_zed_debug_config;
use crate::health_checker::check_health;
use crate::port_allocator::{default_is_port_free, detect_port_conflicts};
use crate::process_registry::{ProcessRegistry, default_data_dir};
use crate::runtime_resolver::resolve_existing_bench_node;
use crate::types::BenchSource;

const PROTOCOL_VERSION: &str = "2024-11-05";
const SERVER_NAME: &str = "frappe-studio-mcp";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct McpServerConfig {
    pub default_scan_roots: Vec<PathBuf>,
    pub default_manual_benches: Vec<PathBuf>,
    pub data_dir: PathBuf,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            default_scan_roots: vec![PathBuf::from("~/frappe-benches")],
            default_manual_benches: Vec::new(),
            data_dir: default_data_dir(),
        }
    }
}

pub fn run_stdio_server(
    reader: impl BufRead,
    mut writer: impl Write,
    config: &McpServerConfig,
) -> Result<()> {
    for line_result in reader.lines() {
        let line = line_result?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(request) => handle_jsonrpc_message(&request, config),
            Err(error) => Some(jsonrpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {error}"),
            )),
        };
        if let Some(payload) = response {
            writeln!(writer, "{}", serde_json::to_string(&payload)?)?;
            writer.flush()?;
        }
    }
    Ok(())
}

pub fn handle_jsonrpc_message(request: &Value, config: &McpServerConfig) -> Option<Value> {
    let method = request.get("method").and_then(Value::as_str)?;
    let id = request.get("id").cloned();

    if method.starts_with("notifications/") || id.is_none() {
        return None;
    }
    let id = id.unwrap_or(Value::Null);
    let params = request.get("params").cloned().unwrap_or(Value::Null);

    let response = match method {
        "initialize" => jsonrpc_result(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "version": SERVER_VERSION
                }
            }),
        ),
        "ping" => jsonrpc_result(id, json!({})),
        "tools/list" => jsonrpc_result(id, json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(id, &params, config),
        other => jsonrpc_error(id, -32601, &format!("Method not found: {other}")),
    };

    Some(response)
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "frappe_studio_list_benches",
            "description": "Discover local Frappe benches, their running/debug status, ports, sites, apps, and port conflicts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scan_roots": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional parent directories to scan for benches."
                    },
                    "workspace_folders": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional workspace paths to search upward for an enclosing bench."
                    },
                    "manual_benches": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional explicit bench directories."
                    }
                }
            }
        },
        {
            "name": "frappe_studio_health",
            "description": "Check local Frappe development prerequisites (pilot, bench fallback, redis-server, MariaDB, uv, fnm, python3, node, git) and host OS/WSL2 environment.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "frappe_studio_get_site_apps",
            "description": "List apps currently installed on a Frappe site using `pilot -b <bench> list-site-apps <site>` (Pilot) or `bench --site <site> list-apps` (legacy bench).",
            "inputSchema": {
                "type": "object",
                "required": ["bench_path", "site_name"],
                "properties": {
                    "bench_path": { "type": "string" },
                    "site_name": { "type": "string" }
                }
            }
        },
        {
            "name": "frappe_studio_find_doctypes",
            "description": "Search DocType JSON definitions across apps in a Frappe bench without requiring a running database.",
            "inputSchema": {
                "type": "object",
                "required": ["bench_path"],
                "properties": {
                    "bench_path": { "type": "string" },
                    "app_name": { "type": "string", "description": "Optional app name filter." },
                    "query": { "type": "string", "description": "Optional case-insensitive substring filter on DocType name or module." },
                    "limit": { "type": "integer", "description": "Maximum results to return (default 50)." }
                }
            }
        },
        {
            "name": "frappe_studio_doctype_info",
            "description": "Read a DocType JSON schema (fields, permissions, flags, and controller file paths) from a Frappe bench.",
            "inputSchema": {
                "type": "object",
                "required": ["bench_path", "doctype"],
                "properties": {
                    "bench_path": { "type": "string" },
                    "doctype": { "type": "string", "description": "DocType name (for example 'Sales Invoice' or 'sales_invoice')." },
                    "app_name": { "type": "string", "description": "Optional app name to disambiguate." }
                }
            }
        },
        {
            "name": "frappe_studio_setup_debugger",
            "description": "Generate or update a Benchpress/Zed `.zed/debug.json` Debugpy configuration for a Frappe bench.",
            "inputSchema": {
                "type": "object",
                "required": ["bench_path"],
                "properties": {
                    "bench_path": { "type": "string" },
                    "target_dir": { "type": "string", "description": "Directory where `.zed/debug.json` should be written (defaults to bench_path)." }
                }
            }
        }
    ])
}

fn handle_tool_call(id: Value, params: &Value, config: &McpServerConfig) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(id, -32602, "Missing tool `name`");
    };
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let execution = match name {
        "frappe_studio_list_benches" => tool_list_benches(&arguments, config),
        "frappe_studio_health" => tool_health(),
        "frappe_studio_get_site_apps" => tool_get_site_apps(&arguments),
        "frappe_studio_find_doctypes" => tool_find_doctypes(&arguments),
        "frappe_studio_doctype_info" => tool_doctype_info(&arguments),
        "frappe_studio_setup_debugger" => tool_setup_debugger(&arguments),
        other => Err(anyhow::anyhow!("Unknown tool: {other}")),
    };

    match execution {
        Ok(value) => {
            let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
            jsonrpc_result(
                id,
                json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": false
                }),
            )
        }
        Err(error) => jsonrpc_result(
            id,
            json!({
                "content": [{ "type": "text", "text": format!("Error: {error}") }],
                "isError": true
            }),
        ),
    }
}

fn tool_list_benches(arguments: &Value, config: &McpServerConfig) -> Result<Value> {
    let scan_roots = read_path_array(arguments, "scan_roots")
        .unwrap_or_else(|| config.default_scan_roots.clone());
    let workspace_folders = read_path_array(arguments, "workspace_folders").unwrap_or_default();
    let manual_benches = read_path_array(arguments, "manual_benches")
        .unwrap_or_else(|| config.default_manual_benches.clone());

    let mut benches = discover_benches(&DiscoverBenchesOptions {
        workspace_folders,
        scan_roots,
        manual_benches,
        pilot_benches_dir: None,
        home_dir: None,
    });

    let registry = ProcessRegistry::new(config.data_dir.clone());
    registry.hydrate_benches(&mut benches, "mcp")?;

    let snapshot = benches.clone();
    for bench in &mut benches {
        let mut checker = default_is_port_free;
        bench.port_conflicts = detect_port_conflicts(bench, &snapshot, Some(&mut checker));
    }

    Ok(json!({
        "count": benches.len(),
        "benches": benches,
    }))
}

fn tool_health() -> Result<Value> {
    Ok(serde_json::to_value(check_health())?)
}

fn tool_get_site_apps(arguments: &Value) -> Result<Value> {
    let bench_path = required_string(arguments, "bench_path")?;
    let site_name = required_string(arguments, "site_name")?;
    let bench = inspect_bench(Path::new(&bench_path), BenchSource::Manual)
        .with_context(|| format!("Not a valid Frappe bench: {bench_path}"))?;
    let node = resolve_existing_bench_node(None, bench.node_path.as_deref());
    let result = list_site_apps(&bench, &site_name, node.node_bin_dir.as_deref())?;
    Ok(serde_json::to_value(result)?)
}

#[derive(Clone, Debug)]
struct DiscoveredDocType {
    name: String,
    app: String,
    module: String,
    json_path: PathBuf,
}

fn collect_bench_doctypes(bench_path: &Path, app_filter: Option<&str>) -> Vec<DiscoveredDocType> {
    let apps_dir = bench_path.join("apps");
    let Ok(app_entries) = fs::read_dir(&apps_dir) else {
        return Vec::new();
    };

    let mut results = Vec::new();
    for app_entry in app_entries.filter_map(Result::ok) {
        let app_root = app_entry.path();
        if !app_root.is_dir() {
            continue;
        }
        let Some(app_name) = app_entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if let Some(filter) = app_filter {
            if !app_name.eq_ignore_ascii_case(filter) {
                continue;
            }
        }

        let package_dir = app_root.join(&app_name);
        let Ok(module_entries) = fs::read_dir(&package_dir) else {
            continue;
        };
        for module_entry in module_entries.filter_map(Result::ok) {
            let module_dir = module_entry.path();
            if !module_dir.is_dir() {
                continue;
            }
            let Some(module_name) = module_entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let doctype_root = module_dir.join("doctype");
            let Ok(dt_entries) = fs::read_dir(&doctype_root) else {
                continue;
            };
            for dt_entry in dt_entries.filter_map(Result::ok) {
                let dt_dir = dt_entry.path();
                if !dt_dir.is_dir() {
                    continue;
                }
                let Some(dt_slug) = dt_entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let json_path = dt_dir.join(format!("{dt_slug}.json"));
                if !json_path.is_file() {
                    continue;
                }
                let display_name = fs::read_to_string(&json_path)
                    .ok()
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                    .and_then(|val| val.get("name").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or(dt_slug);
                results.push(DiscoveredDocType {
                    name: display_name,
                    app: app_name.clone(),
                    module: module_name.clone(),
                    json_path,
                });
            }
        }
    }

    results.sort_by(|left, right| {
        left.app
            .cmp(&right.app)
            .then_with(|| left.name.cmp(&right.name))
    });
    results
}

fn tool_find_doctypes(arguments: &Value) -> Result<Value> {
    let bench_path = PathBuf::from(required_string(arguments, "bench_path")?);
    let app_filter = arguments
        .get("app_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let query = arguments
        .get("query")
        .and_then(Value::as_str)
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    let limit = arguments
        .get("limit")
        .and_then(Value::as_u64)
        .map(|value| value.min(500) as usize)
        .unwrap_or(50);

    let all = collect_bench_doctypes(&bench_path, app_filter);
    let filtered: Vec<Value> = all
        .into_iter()
        .filter(|item| match &query {
            Some(q) => {
                item.name.to_ascii_lowercase().contains(q)
                    || item.module.to_ascii_lowercase().contains(q)
            }
            None => true,
        })
        .take(limit)
        .map(|item| {
            json!({
                "name": item.name,
                "app": item.app,
                "module": item.module,
                "json_path": item.json_path,
            })
        })
        .collect();

    Ok(json!({
        "count": filtered.len(),
        "doctypes": filtered,
    }))
}

fn tool_doctype_info(arguments: &Value) -> Result<Value> {
    let bench_path = PathBuf::from(required_string(arguments, "bench_path")?);
    let doctype = required_string(arguments, "doctype")?;
    let app_filter = arguments
        .get("app_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let normalized_query = normalize_doctype_key(&doctype);
    let all = collect_bench_doctypes(&bench_path, app_filter);
    let matched = all
        .into_iter()
        .find(|item| normalize_doctype_key(&item.name) == normalized_query)
        .with_context(|| format!("DocType `{doctype}` not found in {}", bench_path.display()))?;

    let raw = fs::read_to_string(&matched.json_path)?;
    let schema: Value = serde_json::from_str(&raw)?;
    let fields: Vec<Value> = schema
        .get("fields")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .map(|field| {
                    json!({
                        "fieldname": field.get("fieldname").cloned().unwrap_or(Value::Null),
                        "fieldtype": field.get("fieldtype").cloned().unwrap_or(Value::Null),
                        "label": field.get("label").cloned().unwrap_or(Value::Null),
                        "options": field.get("options").cloned().unwrap_or(Value::Null),
                        "reqd": field.get("reqd").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let stem = matched
        .json_path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let parent_dir = matched.json_path.parent().unwrap_or(Path::new(""));
    let py_controller = parent_dir.join(format!("{stem}.py"));
    let js_controller = parent_dir.join(format!("{stem}.js"));

    Ok(json!({
        "name": matched.name,
        "app": matched.app,
        "module": schema.get("module").cloned().unwrap_or_else(|| json!(matched.module)),
        "istable": schema.get("istable").cloned().unwrap_or(json!(0)),
        "issingle": schema.get("issingle").cloned().unwrap_or(json!(0)),
        "is_submittable": schema.get("is_submittable").cloned().unwrap_or(json!(0)),
        "json_path": matched.json_path,
        "py_controller": py_controller.is_file().then_some(py_controller),
        "js_controller": js_controller.is_file().then_some(js_controller),
        "field_count": fields.len(),
        "fields": fields,
        "permissions": schema.get("permissions").cloned().unwrap_or(json!([])),
    }))
}

fn tool_setup_debugger(arguments: &Value) -> Result<Value> {
    let bench_path = PathBuf::from(required_string(arguments, "bench_path")?);
    let target_dir = arguments
        .get("target_dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| bench_path.clone());

    let bench = inspect_bench(&bench_path, BenchSource::Manual)
        .with_context(|| format!("Not a valid Frappe bench: {}", bench_path.display()))?;
    let generated = generate_zed_debug_config(&bench, &target_dir)?;

    Ok(json!({
        "config_path": generated.config_path,
        "label": generated.label,
        "webserver_port": generated.webserver_port,
    }))
}

fn normalize_doctype_key(name: &str) -> String {
    name.trim()
        .to_ascii_lowercase()
        .replace([' ', '-'], "_")
}

fn required_string(arguments: &Value, key: &str) -> Result<String> {
    let Some(value) = arguments
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    else {
        bail!("Missing required string argument `{key}`.");
    };
    Ok(value.to_string())
}

fn read_path_array(arguments: &Value, key: &str) -> Option<Vec<PathBuf>> {
    let items = arguments.get(key)?.as_array()?;
    Some(
        items
            .iter()
            .filter_map(Value::as_str)
            .map(PathBuf::from)
            .collect(),
    )
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_initialize_tools_list_and_doctype_queries() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let bench = temp.path().join("demo-bench");
        let doctype_dir = bench.join("apps/my_app/my_app/billing/doctype/invoice_item");
        fs::create_dir_all(&doctype_dir)?;
        fs::create_dir_all(bench.join("sites"))?;
        fs::create_dir_all(bench.join("env/bin"))?;
        fs::write(bench.join("env/bin/python"), "")?;
        fs::write(
            doctype_dir.join("invoice_item.json"),
            r#"{
                "name": "Invoice Item",
                "module": "Billing",
                "istable": 1,
                "fields": [
                    {"fieldname": "item_code", "fieldtype": "Link", "label": "Item Code", "options": "Item", "reqd": 1}
                ]
            }"#,
        )?;
        fs::write(doctype_dir.join("invoice_item.py"), "class InvoiceItem: pass\n")?;

        let config = McpServerConfig {
            default_scan_roots: vec![temp.path().to_path_buf()],
            default_manual_benches: Vec::new(),
            data_dir: temp.path().join("data"),
        };

        let init = handle_jsonrpc_message(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            &config,
        )
        .context("initialize must return response")?;
        assert_eq!(init["result"]["serverInfo"]["name"], "frappe-studio-mcp");

        let tools = handle_jsonrpc_message(
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            &config,
        )
        .context("tools/list must return response")?;
        let tool_list = tools["result"]["tools"]
            .as_array()
            .context("tools array")?;
        assert_eq!(tool_list.len(), 6);

        let found = handle_jsonrpc_message(
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "frappe_studio_find_doctypes",
                    "arguments": {
                        "bench_path": bench,
                        "query": "invoice"
                    }
                }
            }),
            &config,
        )
        .context("find_doctypes response")?;
        assert_eq!(found["result"]["isError"], false);
        let found_text = found["result"]["content"][0]["text"]
            .as_str()
            .context("text content")?;
        assert!(found_text.contains("Invoice Item"));

        let info = handle_jsonrpc_message(
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "frappe_studio_doctype_info",
                    "arguments": {
                        "bench_path": bench,
                        "doctype": "Invoice Item"
                    }
                }
            }),
            &config,
        )
        .context("doctype_info response")?;
        let info_text = info["result"]["content"][0]["text"]
            .as_str()
            .context("info text")?;
        assert!(info_text.contains("item_code"));
        assert!(info_text.contains("invoice_item.py"));

        let debug = handle_jsonrpc_message(
            &json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "frappe_studio_setup_debugger",
                    "arguments": {
                        "bench_path": bench
                    }
                }
            }),
            &config,
        )
        .context("setup_debugger response")?;
        assert_eq!(debug["result"]["isError"], false);
        assert!(bench.join(".zed/debug.json").is_file());
        Ok(())
    }
}
