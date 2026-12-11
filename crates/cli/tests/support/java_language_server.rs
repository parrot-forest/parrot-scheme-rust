use parrot_scheme_rust::{SourceIdentity, standard_libraries};
use parrot_scheme_rust_cli::{api_catalog::ApiCatalog, json_io, language_server::LanguageServer};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::Cursor};
const URI: &str = "file:///编辑.ss";
fn notice(method: &str, params: Value) -> Value {
    let mut value = json!({"jsonrpc":"2.0","method":method});
    if !params.is_null() {
        value["params"] = params;
    }
    value
}
fn request(method: &str, id: i32, params: Value) -> Value {
    let mut v = notice(method, params);
    v["id"] = json!(id);
    v
}
fn text(source: &str, version: i32) -> Value {
    json!({"textDocument":{"uri":URI,"version":version,"text":source}})
}
fn location(line: i32, character: i32) -> Value {
    json!({"textDocument":{"uri":URI},"position":{"line":line,"character":character}})
}
fn changed(source: &str, version: i32) -> Value {
    json!({"textDocument":{"uri":URI,"version":version},"contentChanges":[{"text":source}]})
}
fn response(results: &[Value], id: i32) -> &Value {
    results.iter().find(|r| r["id"] == id).unwrap()
}
fn session(messages: Vec<Value>) -> Vec<Value> {
    let mut all = vec![request("initialize", 1, json!({}))];
    all.extend(messages);
    all.push(request("shutdown", 98, Value::Null));
    all.push(notice("exit", Value::Null));
    let mut input = vec![];
    for m in all {
        json_io::write(&mut input, &m).unwrap();
    }
    let mut output = vec![];
    assert_eq!(
        LanguageServer::new(Cursor::new(input), &mut output)
            .unwrap()
            .run()
            .unwrap(),
        0
    );
    let mut input = Cursor::new(output);
    let mut results = vec![];
    while let Some(frame) = json_io::read(&mut input).unwrap() {
        results.push(frame);
    }
    results
}
#[test]
fn initialization_declares_conservative_capabilities_and_utf16() {
    let results = session(vec![]);
    let capabilities = &response(&results, 1)["result"]["capabilities"];
    assert_eq!(capabilities["positionEncoding"], "utf-16");
    assert_eq!(capabilities["experimental"]["executesTransformers"], false);
}

fn assert_publish_failure(frame: usize) {
    use std::io::{self, Write};
    struct Output {
        flushes: usize,
        fail_at: usize,
    }
    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            if self.flushes == self.fail_at {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "diagnostics sink closed",
                ));
            }
            Ok(())
        }
    }
    let mut input = Vec::new();
    for message in [
        request("initialize", 1, json!({})),
        notice("textDocument/didOpen", text("x", 1)),
        notice("textDocument/didChange", changed("y", 2)),
        notice("textDocument/didClose", json!({"textDocument":{"uri":URI}})),
        request("shutdown", 9, Value::Null),
    ] {
        json_io::write(&mut input, &message).unwrap();
    }
    let mut output = Output {
        flushes: 0,
        fail_at: frame,
    };
    let error = LanguageServer::new(Cursor::new(input), &mut output)
        .unwrap()
        .run()
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(error.to_string(), "diagnostics sink closed");
    assert_eq!(output.flushes, frame);
}

#[test]
fn doc_transport_open() {
    assert_publish_failure(2);
}
#[test]
fn doc_transport_change() {
    assert_publish_failure(3);
}
#[test]
fn doc_transport_close() {
    assert_publish_failure(4);
}

#[test]
fn doc_transport_rejection_and_position_errors() {
    let mut changes = changed("y", 2);
    changes["contentChanges"] = json!([42]);
    let results = session(vec![
        notice("textDocument/didOpen", text("x", 1)),
        request("textDocument/hover", 2, location(-1, 0)),
        request("textDocument/definition", 3, location(0, -1)),
        request(
            "textDocument/completion",
            4,
            json!({"textDocument":{"uri":URI},"position":{"line":-1}}),
        ),
        notice("textDocument/didChange", changes),
        request("textDocument/hover", 5, location(0, 0)),
        notice("textDocument/didOpen", text("(define y 2) y", 3)),
        request("textDocument/definition", 6, location(0, 13)),
    ]);
    for (id, message) in [
        (2, "Position outside document"),
        (3, "Position outside document"),
        (4, "Expected integer: character"),
        (5, "Document is not open"),
    ] {
        assert_eq!(
            response(&results, id)["error"],
            json!({"code":-32602,"message":message})
        );
    }
    let log = results
        .iter()
        .find(|r| r["method"] == "window/logMessage")
        .unwrap();
    assert_eq!(log["params"]["message"], "Expected full-text change object");
    assert_eq!(
        response(&results, 6)["result"]["range"]["start"]["character"],
        8
    );
}
#[test]
fn definition_uses_utf16_and_lexical_shadowing() {
    let results = session(vec![
        notice(
            "textDocument/didOpen",
            text(";\u{1f600}\r\n(define 中文 1) (lambda (中文) 中文)", 1),
        ),
        request("textDocument/definition", 2, location(1, 27)),
    ]);
    let start = &response(&results, 2)["result"]["range"]["start"];
    assert_eq!(start["character"], 23);
    assert_eq!(start["line"], 1);
}
#[test]
fn change_clears_old_index_and_publishes_versioned_hash_diagnostics() {
    let results = session(vec![
        notice("textDocument/didOpen", text("(define x 1) x", 1)),
        notice("textDocument/didChange", changed("(define y 2) y", 2)),
        request("textDocument/definition", 2, location(0, 13)),
        notice("textDocument/didChange", changed("(define y 2]", 3)),
        request("textDocument/definition", 3, location(0, 8)),
    ]);
    assert_eq!(
        response(&results, 2)["result"]["range"]["start"]["character"],
        8
    );
    assert!(response(&results, 3)["result"].is_null());
    let diagnostic = &results
        .iter()
        .find(|r| r["method"] == "textDocument/publishDiagnostics" && r["params"]["version"] == 3)
        .unwrap()["params"]["diagnostics"][0];
    assert_eq!(diagnostic["data"]["version"], 3);
    assert_eq!(
        diagnostic["data"]["sourceSha256"],
        SourceIdentity::text(URI, "(define y 2]").sha256
    );
}
#[test]
fn stale_changes_are_ignored_and_close_drops_definitions() {
    let results = session(vec![
        notice("textDocument/didOpen", text("(define x 1) x", 4)),
        notice("textDocument/didChange", changed("(", 3)),
        request("textDocument/definition", 2, location(0, 13)),
        notice("textDocument/didClose", text("", 0)),
        request("textDocument/definition", 3, location(0, 0)),
    ]);
    assert!(response(&results, 2)["result"].is_object());
    assert_eq!(response(&results, 3)["error"]["code"], -32602);
    assert_eq!(
        results[results.len() - 3]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}
#[test]
fn completion_and_hover_use_runtime_exports_and_frozen_signatures() {
    let results = session(vec![
        notice("textDocument/didOpen", text("(define apple 1) (app)", 1)),
        request("textDocument/completion", 2, location(0, 20)),
        notice("textDocument/didChange", changed("(map values '(1 2))", 2)),
        request("textDocument/hover", 3, location(0, 2)),
    ]);
    let items = response(&results, 2)["result"]["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["label"] == "apple"));
    assert!(items.iter().any(|i| i["label"] == "append"));
    assert!(
        response(&results, 3)["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("https://www.r6rs.org/")
    );
}
#[test]
fn hover_uses_reader_decoded_names_and_preserves_original_token_ranges() {
    for (source, offset, expected, local) in [
        ("map", 1, "map", false),
        (r"\x6d;ap", 2, "map", false),
        (r"m\x61;p", 2, "map", false),
        (r"\x6d;\x61;\x70;", 2, "map", false),
        ("(define a 1) a", 13, "a", true),
        (r"(define \x61; 1) \x61;", 18, "a", true),
        (r"(define \x4e2d; 1) \x4e2d;", 20, "中", true),
    ] {
        let results = session(vec![
            notice("textDocument/didOpen", text(source, 1)),
            request("textDocument/hover", 2, location(0, offset)),
        ]);
        let result = &response(&results, 2)["result"];
        let value = result["contents"]["value"].as_str().unwrap();
        if local {
            assert_eq!(value, format!("`{expected}`\n\nlocal lexical binding"));
        } else {
            assert!(value.starts_with(&format!("`{expected}`\n\n")), "{value}");
            assert!(value.contains("https://www.r6rs.org/"));
        }
        assert!(result["range"]["start"]["character"].as_i64().unwrap() <= offset.into());
        assert_eq!(result["range"]["end"]["character"], source.len());
    }
}
#[test]
fn formatting_and_symbols_do_not_evaluate_transformers() {
    let source =
        "(define-syntax m (lambda (x) (let loop () (loop))))\n(define (f x)\n(+ x 1))\n(m)";
    let results = session(vec![
        notice("textDocument/didOpen", text(source, 1)),
        request("textDocument/formatting", 2, text("", 0)),
        request("textDocument/documentSymbol", 3, text("", 0)),
    ]);
    assert!(
        response(&results, 2)["result"][0]["newText"]
            .as_str()
            .unwrap()
            .contains("\n  (+ x 1)")
    );
    assert!(
        response(&results, 3)["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["name"] == "f")
    );
}
#[test]
fn unsupported_methods_and_malformed_params_return_errors_and_survive() {
    let results = session(vec![
        request("missing", 2, Value::Null),
        request("textDocument/definition", 3, json!({})),
        request("initialized", 4, Value::Null),
        request("textDocument/didOpen", 5, text("42", 1)),
    ]);
    for (id, code) in [(2, -32601), (3, -32602), (4, -32601), (5, -32601)] {
        assert_eq!(response(&results, id)["error"]["code"], code);
    }
}
#[test]
fn rejected_incremental_update_cannot_leave_stale_index() {
    let mut update = changed("new", 2);
    update["contentChanges"][0]["range"] = json!({});
    let results = session(vec![
        notice("textDocument/didOpen", text("(define x 1) x", 1)),
        notice("textDocument/didChange", update),
        request("textDocument/definition", 2, location(0, 13)),
    ]);
    assert_eq!(response(&results, 2)["error"]["code"], -32602);
}
#[test]
fn bounds_are_enforced_and_shutdown_required_for_successful_exit() {
    let messages = (0..33)
        .map(|i| {
            let mut p = text("42", 1);
            p["textDocument"]["uri"] = json!(format!("file:///{i}"));
            notice("textDocument/didOpen", p)
        })
        .collect();
    assert!(
        session(messages)
            .iter()
            .any(|r| r["method"] == "window/logMessage")
    );
    let mut input = vec![];
    json_io::write(&mut input, &notice("exit", Value::Null)).unwrap();
    assert_eq!(
        LanguageServer::new(Cursor::new(input), vec![])
            .unwrap()
            .run()
            .unwrap(),
        1
    );
}
#[test]
fn invalid_json_frame_returns_parse_error_and_next_frame_works() {
    let mut input = b"Content-Length: 4\r\n\r\nnope".to_vec();
    for message in [
        request("initialize", 1, json!({})),
        request("shutdown", 2, Value::Null),
        notice("exit", Value::Null),
    ] {
        json_io::write(&mut input, &message).unwrap();
    }
    let mut output = vec![];
    assert_eq!(
        LanguageServer::new(Cursor::new(input), &mut output)
            .unwrap()
            .run()
            .unwrap(),
        0
    );
    assert_eq!(
        json_io::read(&mut Cursor::new(output)).unwrap().unwrap()["error"]["code"],
        -32700
    );
}
#[test]
fn api_catalog_uses_all_runtime_exports_and_all_frozen_shapes() {
    let catalog = ApiCatalog::new().unwrap();
    let names: BTreeSet<_> = standard_libraries()
        .flat_map(|l| l.values.iter().chain(l.syntax.iter()).copied())
        .collect();
    assert_eq!(names, catalog.entries.keys().map(String::as_str).collect());
    assert_eq!(catalog.declaration_count, 748);
    assert_eq!(
        catalog
            .entries
            .values()
            .flat_map(|e| e.libraries.iter())
            .collect::<BTreeSet<_>>()
            .len(),
        26
    );
    assert!(!catalog.entries["eval"].libraries.contains("(rnrs (6))"));
    assert!(
        catalog.entries["map"]
            .declarations
            .iter()
            .any(|d| d["shape"].as_str().unwrap().starts_with("(map "))
    );
    let streams = std::sync::Arc::<super::Streams>::default();
    assert_eq!(streams.run(&["--api-json"]), 0);
    assert_eq!(
        json_io::parse(&streams.output()).unwrap()["declarationsSha256"],
        catalog.declarations_sha256
    );
}

pub(super) fn process(directory: &super::Directory, input: &[u8], args: &[&str]) -> Vec<u8> {
    use std::{
        fs,
        io::Write,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let out = directory.0.join("stdout");
    let err = directory.0.join("stderr");
    let mut child = Command::new(env!("CARGO_BIN_EXE_parrot-scheme-rust"))
        .args(args)
        .current_dir(&directory.0)
        .stdin(Stdio::piped())
        .stdout(fs::File::create(&out).unwrap())
        .stderr(fs::File::create(&err).unwrap())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("packaged language tool exceeded original 20s limit");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(
        status.code(),
        Some(0),
        "{}",
        fs::read_to_string(&err).unwrap()
    );
    assert_eq!(fs::read_to_string(err).unwrap(), "");
    fs::read(out).unwrap()
}

#[test]
fn packaged_api_and_formatter_use_resources_outside_repository() {
    let directory = super::Directory::new();
    let catalog =
        json_io::parse(std::str::from_utf8(&process(&directory, b"", &["--api-json"])).unwrap())
            .unwrap();
    assert_eq!(catalog["declarationCount"], 748);
    assert!(catalog["exports"].as_array().unwrap().len() > 500);
    let source = directory.file("格式.ss", "(define (f x)\n(+ x 1))\n");
    assert_eq!(
        String::from_utf8(process(&directory, b"", &["--format", &source])).unwrap(),
        "(define (f x)\n  (+ x 1))\n"
    );
}

#[test]
fn packaged_lsp_uses_real_stdio_frames_without_logs() {
    let directory = super::Directory::new();
    let mut input = vec![];
    for message in [
        request("initialize", 1, json!({})),
        notice("textDocument/didOpen", text("(define x 42) x", 1)),
        request("textDocument/definition", 2, location(0, 14)),
        request("shutdown", 3, Value::Null),
        notice("exit", Value::Null),
    ] {
        json_io::write(&mut input, &message).unwrap();
    }
    let output = process(&directory, &input, &["--lsp"]);
    let mut output = Cursor::new(output);
    let initialization = json_io::read(&mut output).unwrap().unwrap();
    assert!(initialization["result"].get("capabilities").is_some());
    assert_eq!(
        initialization["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        json_io::read(&mut output).unwrap().unwrap()["method"],
        "textDocument/publishDiagnostics"
    );
    assert_eq!(
        json_io::read(&mut output).unwrap().unwrap()["result"]["range"]["start"]["character"],
        8
    );
    assert!(json_io::read(&mut output).unwrap().unwrap()["result"].is_null());
    assert!(json_io::read(&mut output).unwrap().is_none());
}

#[test]
fn positions_accept_exact_decimal_integers_without_rounding_fractions() {
    let mut document = text("(define x 42) x", 1);
    document["textDocument"]["version"] = json_io::parse("1.0").unwrap();
    let mut exact = location(0, 14);
    exact["position"]["character"] = json_io::parse("1.4e1").unwrap();
    let mut fractional = location(0, 14);
    fractional["position"]["character"] = json_io::parse("14.00000000000000000001").unwrap();
    let results = session(vec![
        notice("textDocument/didOpen", document),
        request("textDocument/definition", 2, exact),
        request("textDocument/definition", 3, fractional),
    ]);
    assert_eq!(
        response(&results, 2)["result"]["range"]["start"]["character"],
        8
    );
    assert_eq!(response(&results, 3)["error"]["code"], -32602);
}
