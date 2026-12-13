use parrot_scheme_rust::{Engine, EngineConfig, OsFileSystem, Vm};
use std::sync::Arc;

fn hex(text: &str) -> String {
    text.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let source = std::fs::read_to_string(&args[2]).expect("读取测试程序");
    let mut engine = Engine::new(match args[1].as_str() {
        "explicit-os" => EngineConfig {
            filesystem: Some(Arc::new(OsFileSystem).into()),
            ..Default::default()
        },
        "disabled" => EngineConfig {
            filesystem: None,
            ..Default::default()
        },
        _ => EngineConfig::default(),
    });
    let outcome = match args[1].as_str() {
        "vm" => Vm::default().eval(&source),
        "interaction" => engine.interaction().and_then(|session| {
            session.evaluate("files.ss", &source)
        }),
        _ => engine.evaluate_named("files.ss", &source),
    };
    let outcome = match (outcome, engine.close()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), _) | (_, Err(error)) => Err(error),
    };
    println!("O\t");
    match outcome {
        Ok(result) => {
            for value in result.values {
                println!("V\t{}", hex(&value));
            }
            println!("S\tnone");
        }
        Err(error) => println!("E\t{}", error.kind.code()),
    }
}
