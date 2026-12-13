use crate::json_io;
use parrot_scheme_rust::{SourceIdentity, standard_libraries};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub libraries: BTreeSet<String>,
    pub kinds: BTreeSet<String>,
    pub declarations: Vec<Value>,
}
impl Entry {
    pub fn json(&self) -> Value {
        json!({"name":self.name,"libraries":self.libraries,"kinds":self.kinds,"declarations":self.declarations})
    }
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "`{}`\n\n{}",
            self.name,
            self.libraries
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
        for declaration in &self.declarations {
            out.push_str(&format!(
                "\n\n`{}`\n\n{}",
                declaration["shape"].as_str().unwrap(),
                declaration["url"].as_str().unwrap()
            ));
        }
        out
    }
}
pub struct ApiCatalog {
    pub entries: BTreeMap<String, Entry>,
    pub declarations_sha256: String,
    pub declaration_count: usize,
}
impl ApiCatalog {
    pub fn new() -> io::Result<Self> {
        let mut entries = BTreeMap::new();
        for library in standard_libraries() {
            for (kind, names) in [("value", library.values), ("syntax", library.syntax)] {
                for name in names {
                    let entry = entries.entry((*name).to_string()).or_insert_with(|| Entry {
                        name: (*name).into(),
                        libraries: BTreeSet::new(),
                        kinds: BTreeSet::new(),
                        declarations: vec![],
                    });
                    entry
                        .libraries
                        .insert(format!("(rnrs {} (6))", library.component));
                    entry.kinds.insert(kind.into());
                    if !matches!(
                        library.component,
                        "eval" | "mutable-pairs" | "mutable-strings" | "r5rs"
                    ) {
                        entry.libraries.insert("(rnrs (6))".into());
                    }
                }
            }
        }
        let text = include_str!("../resources/r6rs-declarations.json");
        let pages = json_io::parse(text)?;
        let mut count = 0;
        for page in pages
            .as_array()
            .ok_or_else(|| io::Error::other("Invalid frozen declaration catalog"))?
        {
            for shape in page["declarations"]
                .as_array()
                .ok_or_else(|| io::Error::other("Invalid declaration page"))?
            {
                count += 1;
                let Some(shape_text) = shape.as_str() else {
                    return Err(io::Error::other("Invalid declaration shape"));
                };
                let name = shape_text
                    .trim_start_matches('(')
                    .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
                    .next()
                    .unwrap_or("");
                if let Some(entry) = entries.get_mut(name) {
                    entry
                        .declarations
                        .push(json!({"shape":shape,"chapter":page["chapter"],"url":page["url"]}));
                }
            }
        }
        Ok(Self {
            entries,
            declarations_sha256: SourceIdentity::try_text_digest(text)
                .map_err(|_| io::ErrorKind::OutOfMemory)?,
            declaration_count: count,
        })
    }
    pub fn json(&self) -> Value {
        json!({"schemaVersion":1,"language":"R6RS","declarationsSha256":self.declarations_sha256,"declarationCount":self.declaration_count,"exports":self.entries.values().map(Entry::json).collect::<Vec<_>>()})
    }
}
