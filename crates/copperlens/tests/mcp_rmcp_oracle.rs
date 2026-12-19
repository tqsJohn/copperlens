//! rmcp 3.15.0 客户端 oracle（dev-dependency，REC-06）。所有者：TASK-006
//!
//! 用独立实现的 MCP 客户端驱动 `copperlens mcp` 子进程（TokioChildProcess，清除 COPPERLENS_*）：
//!
//! - legacy 生命周期（`().serve(transport)`）：rmcp 默认请求协议版本 2026-07-28，本服务不支持该版本，
//!   回复 2025-11-25，rmcp 接受；tools/list 的名单与顺序 = CommandSpec 投影；按每个工具 inputSchema
//!   的 required 生成参数调用全部 7 个工具，结果都是 tools/call 结果（不是 JSON-RPC 错误），
//!   isError ⇔ 信封 ok = false，structuredContent 与 TextContent 是同一信封；
//!   audit / annotate 缺 profile 时为 invalid_args，diff 恒为 unsupported_command。
//! - Auto 生命周期（先 server/discover 探测）：本服务立即回 −32601，rmcp 在同一连接上回退到
//!   initialize，远早于 rmcp 自带的 10 s 探测超时。

use std::time::{Duration, Instant};

use copperlens_spec::schema::mcp_tools;
use rmcp::model::{CallToolRequestParams, ProtocolVersion, Tool};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{ClientLifecycleMode, ClientServiceExt, RoleClient, ServiceExt};
use serde_json::{Map, Value};
use tokio::process::Command;

fn server(cwd: &std::path::Path) -> TokioChildProcess {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_copperlens"));
    cmd.arg("mcp").current_dir(cwd);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("COPPERLENS_") {
            cmd.env_remove(key);
        }
    }
    TokioChildProcess::new(cmd).expect("spawn copperlens mcp")
}

/// 只填 inputSchema 的 required 参数：数组 → ["x.gbr"]，out → "out.png"，其余字符串 → "x"。
fn required_arguments(tool: &Tool) -> Map<String, Value> {
    let schema = &tool.input_schema;
    let properties = schema["properties"].as_object().expect("properties");
    schema["required"]
        .as_array()
        .expect("required")
        .iter()
        .map(|name| {
            let name = name.as_str().expect("required names are strings");
            let value = match properties[name]["type"].as_str() {
                Some("array") => Value::from(vec!["x.gbr"]),
                Some("string") if name == "out" => Value::from("out.png"),
                Some("string") => Value::from("x"),
                other => panic!(
                    "{}: unexpected required {name} of type {other:?}",
                    tool.name
                ),
            };
            (name.to_owned(), value)
        })
        .collect()
}

async fn check_tools(client: &RunningService<RoleClient, ()>) {
    let tools = client.list_all_tools().await.expect("tools/list");
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    let expected: Vec<&str> = mcp_tools().iter().map(|tool| tool.name).collect();
    assert_eq!(names, expected);

    for tool in &tools {
        assert!(
            tool.output_schema.is_none(),
            "{}: no outputSchema (D9)",
            tool.name
        );
        let arguments = required_arguments(tool);
        let result = client
            .call_tool(CallToolRequestParams::new(tool.name.clone()).with_arguments(arguments))
            .await
            .unwrap_or_else(|e| panic!("{}: tools/call failed: {e}", tool.name));
        assert_eq!(result.content.len(), 1, "{}", tool.name);
        let text = &result.content[0]
            .as_text()
            .unwrap_or_else(|| panic!("{}: text content", tool.name))
            .text;
        let envelope: Value = serde_json::from_str(text).expect("TextContent is JSON");
        assert_eq!(
            result.structured_content.as_ref(),
            Some(&envelope),
            "{}",
            tool.name
        );
        let ok = envelope["ok"].as_bool().expect("ok");
        assert_eq!(result.is_error, Some(!ok), "{}: {text}", tool.name);
        match tool.name.as_ref() {
            "pcb_diff" => assert_eq!(envelope["error_code"], "unsupported_command", "{text}"),
            // required 参数不含 profile：缺 profile 是 invalid_args
            "pcb_audit" | "pcb_annotate" => {
                assert_eq!(envelope["error_code"], "invalid_args", "{text}");
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn rmcp_client_drives_the_legacy_lifecycle() {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let client = ().serve(server(tmp.path())).await.expect("initialize");
    let info = client.peer_info().expect("server info after initialize");
    assert_eq!(info.protocol_version, ProtocolVersion::V_2025_11_25);
    let server_info = info.server_info.as_ref().expect("serverInfo");
    assert_eq!(server_info.name, "copperlens");
    assert_eq!(server_info.version, env!("CARGO_PKG_VERSION"));
    let tools = info.capabilities.tools.as_ref().expect("tools capability");
    assert_eq!(tools.list_changed, Some(false));

    check_tools(&client).await;
    client.cancel().await.expect("stop the client");
}

#[tokio::test]
async fn rmcp_auto_lifecycle_falls_back_after_discover() {
    let tmp = tempfile::tempdir().expect("create temp dir");
    let started = Instant::now();
    let client = ()
        .serve_with_lifecycle(
            server(tmp.path()),
            ClientLifecycleMode::Auto {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
                legacy_version: Some(ProtocolVersion::V_2025_06_18),
            },
        )
        .await
        .expect("server/discover → −32601 → initialize");
    let elapsed = started.elapsed();
    // rmcp 的探测超时是 10 s；回退必须来自 −32601，而不是超时
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    let info = client.peer_info().expect("server info after initialize");
    assert_eq!(info.protocol_version, ProtocolVersion::V_2025_06_18);

    check_tools(&client).await;
    client.cancel().await.expect("stop the client");
}
