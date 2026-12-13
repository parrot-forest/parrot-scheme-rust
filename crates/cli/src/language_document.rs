use parrot_scheme_rust::{
    Cancellation, Datum, DatumReader, Error, ErrorKind, Limits, LocatedDatum, SourceIdentity,
    SourceSpan,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub character: usize,
}
#[derive(Clone, Debug)]
pub struct Binding {
    pub name: String,
    pub declaration: SourceSpan,
    pub syntax: bool,
}
#[derive(Clone, Debug)]
pub struct Reference {
    pub name: String,
    pub span: SourceSpan,
    pub target: Option<usize>,
}
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    pub start: Position,
    pub end: Position,
    pub version: i64,
    pub source_sha256: Option<String>,
    pub source_encoding_invalid: bool,
}
#[derive(Clone, Debug)]
struct Scope {
    parent: Option<usize>,
    start: usize,
    end: usize,
    slots: BTreeMap<String, usize>,
    bindings: Vec<usize>,
}

/// 保守的静态词法索引。宏操作数不执行、不展开，也不猜测生成绑定。
pub struct LanguageDocument {
    pub uri: String,
    pub version: i64,
    pub text: String,
    pub sha256: Option<String>,
    pub bytes: usize,
    pub declarations: Vec<Binding>,
    pub references: Vec<Reference>,
    pub diagnostics: Vec<Diagnostic>,
    pub indexed_nodes: usize,
    scopes: Vec<Scope>,
    byte_to_utf16: Vec<usize>,
    lines: Vec<usize>,
}
impl LanguageDocument {
    pub fn new(uri: &str, version: i64, text: &str) -> Self {
        Self::with_node_limit(uri, version, text, 50000)
    }
    pub fn from_utf16(uri: &str, version: i64, text: &[u16]) -> Self {
        match String::from_utf16(text) {
            Ok(text) => Self::new(uri, version, &text),
            Err(_) => {
                let mut document = Self::new(uri, version, "");
                document.sha256 = None;
                document.add_diagnostic(
                    "encoding",
                    "Source contains an unpaired Unicode surrogate",
                    0,
                    0,
                );
                document
            }
        }
    }
    pub fn with_node_limit(uri: &str, version: i64, text: &str, limit: usize) -> Self {
        // 摘要或令牌初始化失败后可能持续拒绝所有申请；先备好这一条诊断的存储。
        // 其他文档、索引和诊断构造仍沿用工具层的分配合同。
        let initialization_failure = Diagnostic {
            code: ErrorKind::Resource.code().into(),
            message: String::new(),
            start: Position {
                line: 0,
                character: 0,
            },
            end: Position {
                line: 0,
                character: 0,
            },
            version,
            source_sha256: None,
            source_encoding_invalid: false,
        };
        let mut document = Self {
            uri: uri.into(),
            version,
            text: text.into(),
            sha256: None,
            bytes: text.len(),
            declarations: vec![],
            references: vec![],
            diagnostics: vec![initialization_failure],
            indexed_nodes: 0,
            scopes: vec![],
            byte_to_utf16: vec![0; text.len() + 1],
            lines: vec![0],
        };
        let mut units = 0;
        let mut scalars = text.char_indices().peekable();
        while let Some((at, c)) = scalars.next() {
            document.byte_to_utf16[at..at + c.len_utf8()].fill(units);
            units += c.len_utf16();
            if c == '\n' || c == '\r' && scalars.peek().is_none_or(|(_, next)| *next != '\n') {
                document.lines.push(units);
            }
        }
        document.byte_to_utf16[text.len()] = units;
        match SourceIdentity::try_text_digest(text) {
            Ok(digest) => document.sha256 = Some(digest),
            Err(error) => {
                document.diagnostics[0].message = error.message;
                return document;
            }
        }
        let mut diagnostic_digest = String::new();
        if diagnostic_digest.try_reserve_exact(64).is_err() {
            document.diagnostics[0].message = Error::try_message(
                ErrorKind::Resource,
                "Cannot allocate document diagnostic digest",
            )
            .message;
            return document;
        }
        diagnostic_digest.push_str(document.sha256.as_deref().expect("computed source digest"));
        document.diagnostics[0].source_sha256 = Some(diagnostic_digest);
        let cancellation = match Cancellation::try_new() {
            Ok(cancellation) => cancellation,
            Err(error) => {
                document.diagnostics[0].message = error.message;
                return document;
            }
        };
        document.diagnostics.clear();
        let forms = DatumReader::with_resources(uri, text, Limits::default(), cancellation)
            .and_then(|mut reader| reader.read_all());
        match forms {
            Err(error) => {
                let span = error.span;
                let (start, end) = span.as_ref().map_or((0, 0), |s| {
                    (document.utf16(s.start_byte), document.utf16(s.end_byte))
                });
                document.add_diagnostic(error.kind.code(), &error.message, start, end);
            }
            Ok(forms) => {
                let mut pending = forms.iter().collect::<Vec<_>>();
                let mut count = 0;
                while let Some(node) = pending.pop() {
                    count += 1;
                    if count > limit {
                        break;
                    }
                    pending.extend(&node.children);
                }
                if count > limit {
                    document.add_diagnostic(
                        "tool-index-limit",
                        "Static index node budget exceeded",
                        0,
                        0,
                    );
                } else {
                    document.indexed_nodes = count;
                    let root = document.scope(None, 0, text.len());
                    document.body(&forms, root);
                }
            }
        }
        document
    }
    fn add_diagnostic(&mut self, code: &str, message: &str, start: usize, end: usize) {
        self.diagnostics.push(Diagnostic {
            code: code.into(),
            message: message.into(),
            start: self.position(start),
            end: self.position(end),
            version: self.version,
            source_sha256: self.sha256.clone(),
            source_encoding_invalid: self.sha256.is_none(),
        });
    }
    pub fn utf16(&self, byte: usize) -> usize {
        self.byte_to_utf16[byte.min(self.bytes)]
    }
    fn byte_at_or_after(&self, offset: usize) -> usize {
        self.byte_to_utf16
            .partition_point(|&unit| unit < offset)
            .min(self.bytes)
    }
    pub fn position(&self, offset: usize) -> Position {
        let line = self
            .lines
            .partition_point(|start| *start <= offset)
            .saturating_sub(1);
        Position {
            line,
            character: offset - self.lines[line],
        }
    }
    pub fn offset(&self, line: usize, character: usize) -> Result<usize, &'static str> {
        let start = *self.lines.get(line).ok_or("Position outside document")?;
        let offset = start.checked_add(character).ok_or("Position overflow")?;
        let end = self
            .lines
            .get(line + 1)
            .map_or(self.utf16(self.bytes), |&next| {
                let crlf = self.text[..self.byte_at_or_after(next)].ends_with("\r\n");
                next - 1 - usize::from(crlf)
            });
        if offset > end || self.utf16(self.byte_at_or_after(offset)) != offset {
            return Err("Position splits a scalar or line");
        }
        Ok(offset)
    }
    pub fn reference(&self, offset: usize) -> Option<&Reference> {
        self.references.iter().find(|r| {
            self.utf16(r.span.start_byte) <= offset && offset < self.utf16(r.span.end_byte)
        })
    }
    pub fn visible(&self, offset: usize) -> Vec<&Binding> {
        let mut scope = self
            .scopes
            .iter()
            .enumerate()
            .rev()
            .find(|(_, s)| self.utf16(s.start) <= offset && offset <= self.utf16(s.end))
            .map(|(i, _)| i);
        let mut seen = BTreeSet::new();
        let mut bindings = Vec::new();
        while let Some(i) = scope {
            for &id in &self.scopes[i].bindings {
                let binding = &self.declarations[id];
                if seen.insert(&binding.name) {
                    bindings.push(binding);
                }
            }
            scope = self.scopes[i].parent;
        }
        bindings
    }
    pub fn prefix(&self, offset: usize) -> String {
        let end = self.byte_at_or_after(offset);
        let start = self.text[..end]
            .char_indices()
            .rev()
            .find(|(_, c)| crate::formatter::editor_whitespace(*c) || "()[]\";'`,".contains(*c))
            .map_or(0, |(i, c)| i + c.len_utf8());
        self.text[start..end].into()
    }
    fn scope(&mut self, parent: Option<usize>, start: usize, end: usize) -> usize {
        let index = self.scopes.len();
        self.scopes.push(Scope {
            parent,
            start,
            end,
            slots: BTreeMap::new(),
            bindings: Vec::new(),
        });
        index
    }
    fn local(&mut self, parent: usize, node: &LocatedDatum) -> usize {
        self.scope(Some(parent), node.span.start_byte, node.span.end_byte)
    }
    fn find(&self, mut scope: usize, name: &str) -> Option<usize> {
        loop {
            if let Some(&slot) = self.scopes[scope].slots.get(name) {
                return Some(self.scopes[scope].bindings[slot]);
            }
            scope = self.scopes[scope].parent?;
        }
    }
    fn bind(&mut self, node: &LocatedDatum, scope: usize, syntax: bool) {
        if let Some(name) = symbol(node) {
            let id = self.declarations.len();
            self.declarations.push(Binding {
                name: name.into(),
                declaration: node.span.clone(),
                syntax,
            });
            let local = &mut self.scopes[scope];
            if let Some(&slot) = local.slots.get(name) {
                local.bindings[slot] = id;
            } else {
                local.slots.insert(name.into(), local.bindings.len());
                local.bindings.push(id);
            }
            self.references.push(Reference {
                name: name.into(),
                span: node.span.clone(),
                target: Some(id),
            });
        }
    }
    fn formals(&mut self, node: &LocatedDatum, scope: usize) {
        if symbol(node).is_some() {
            self.bind(node, scope, false);
        } else if matches!(node.value, Datum::List(..)) {
            for child in &node.children {
                self.bind(child, scope, false);
            }
        }
    }
    fn predefine(&mut self, forms: &[LocatedDatum], scope: usize) {
        for node in forms {
            let list = elements(node);
            match list.first().and_then(symbol) {
                Some("begin") => self.predefine(&list[1..], scope),
                Some(head @ ("define" | "define-syntax")) if list.len() > 1 => {
                    let target = elements(&list[1]).first().unwrap_or(&list[1]);
                    self.bind(target, scope, head == "define-syntax");
                }
                _ => {}
            }
        }
    }
    fn body(&mut self, forms: &[LocatedDatum], scope: usize) {
        self.predefine(forms, scope);
        for node in forms {
            self.walk(node, scope);
        }
    }
    fn walk(&mut self, node: &LocatedDatum, scope: usize) {
        if let Some(name) = symbol(node) {
            self.references.push(Reference {
                name: name.into(),
                span: node.span.clone(),
                target: self.find(scope, name),
            });
            return;
        }
        let list = elements(node);
        if list.is_empty() {
            return;
        }
        let head = list.first().and_then(symbol);
        if let Some(binding) = head.and_then(|s| self.find(scope, s)) {
            if self.declarations[binding].syntax
                || !matches!(head, Some("define" | "define-syntax"))
            {
                self.references.push(Reference {
                    name: self.declarations[binding].name.clone(),
                    span: list[0].span.clone(),
                    target: Some(binding),
                });
                if !self.declarations[binding].syntax {
                    for node in &list[1..] {
                        self.walk(node, scope);
                    }
                }
                return;
            }
        }
        match head {
            Some("quote" | "syntax" | "syntax-rules" | "import" | "export") => {}
            Some(head @ ("quasiquote" | "quasisyntax")) => {
                if let Some(node) = list.get(1) {
                    self.template(node, scope, head == "quasisyntax", 1);
                }
            }
            Some("library") => {
                if list.len() > 4 {
                    let local = self.local(scope, node);
                    self.body(&list[4..], local);
                }
            }
            Some("define" | "define-syntax") if list.len() >= 3 => {
                let signature = elements(&list[1]);
                if !signature.is_empty() {
                    let local = self.local(scope, node);
                    for parameter in list[1].children.iter().skip(1) {
                        self.bind(parameter, local, false);
                    }
                    self.body(&list[2..], local);
                } else {
                    for node in &list[2..] {
                        self.walk(node, scope);
                    }
                }
            }
            Some("lambda") if list.len() > 2 => {
                let local = self.local(scope, node);
                self.formals(&list[1], local);
                self.body(&list[2..], local);
            }
            Some("case-lambda") => {
                for clause in &list[1..] {
                    let parts = elements(clause);
                    if parts.len() > 1 {
                        let local = self.local(scope, clause);
                        self.formals(&parts[0], local);
                        self.body(&parts[1..], local);
                    }
                }
            }
            Some(
                kind @ ("let" | "let*" | "letrec" | "letrec*" | "let-values" | "let*-values"
                | "let-syntax" | "letrec-syntax"),
            ) => self.bindings(node, list, scope, kind),
            Some("do") if list.len() >= 3 => {
                let local = self.local(scope, node);
                for binding in elements(&list[1]) {
                    let pair = elements(binding);
                    if pair.len() > 1 {
                        self.walk(&pair[1], scope);
                        self.bind(&pair[0], local, false);
                    }
                }
                for binding in elements(&list[1]) {
                    for step in elements(binding).iter().skip(2) {
                        self.walk(step, local);
                    }
                }
                for node in &list[2..] {
                    self.walk(node, local);
                }
            }
            Some("case") => {
                if let Some(key) = list.get(1) {
                    self.walk(key, scope);
                }
                for clause in list.iter().skip(2) {
                    for node in elements(clause).iter().skip(1) {
                        self.walk(node, scope);
                    }
                }
            }
            Some("guard") if list.len() > 2 => {
                let condition = self.local(scope, &list[1]);
                let clauses = elements(&list[1]);
                if let Some(name) = clauses.first() {
                    self.bind(name, condition, false);
                    for clause in &clauses[1..] {
                        self.walk(clause, condition);
                    }
                }
                let local = self.local(scope, node);
                self.body(&list[2..], local);
            }
            Some("begin") => {
                for node in &list[1..] {
                    self.walk(node, scope);
                }
            }
            Some(
                "syntax-case"
                | "with-syntax"
                | "identifier-syntax"
                | "define-record-type"
                | "define-condition-type"
                | "define-enumeration",
            ) => {}
            _ => {
                for node in list {
                    self.walk(node, scope);
                }
            }
        }
    }
    fn bindings(&mut self, owner: &LocatedDatum, list: &[LocatedDatum], outer: usize, kind: &str) {
        if list.len() < 3 {
            return;
        }
        let named = kind == "let" && symbol(&list[1]).is_some();
        let at = if named { 2 } else { 1 };
        if list.len() <= at + 1 {
            return;
        }
        let recursive = kind.starts_with("letrec");
        let sequential = matches!(kind, "let*" | "let*-values");
        let local = self.scope(
            Some(outer),
            if recursive {
                owner.span.start_byte
            } else {
                list[at].span.end_byte
            },
            owner.span.end_byte,
        );
        let multiple = kind.ends_with("values");
        let syntax = kind.ends_with("syntax");
        if named {
            self.bind(&list[1], local, false);
        }
        if recursive {
            for binding in elements(&list[at]) {
                if let Some(name) = elements(binding).first() {
                    self.bind(name, local, syntax);
                }
            }
        }
        let mut previous = outer;
        for binding in elements(&list[at]) {
            let pair = elements(binding);
            if pair.len() < 2 {
                continue;
            }
            self.walk(
                &pair[1],
                if recursive {
                    local
                } else if sequential {
                    previous
                } else {
                    outer
                },
            );
            if sequential {
                let next = self.scope(Some(previous), pair[1].span.end_byte, owner.span.end_byte);
                if multiple {
                    self.formals(&pair[0], next);
                } else {
                    self.bind(&pair[0], next, syntax);
                }
                previous = next;
            } else if !recursive {
                if multiple {
                    self.formals(&pair[0], local);
                } else {
                    self.bind(&pair[0], local, syntax);
                }
            }
        }
        self.body(&list[at + 1..], if sequential { previous } else { local });
    }
    fn template(&mut self, node: &LocatedDatum, scope: usize, syntax: bool, depth: usize) {
        let list = elements(node);
        if list.len() == 2 {
            let head = symbol(&list[0]);
            if head == Some(if syntax { "quasisyntax" } else { "quasiquote" }) {
                self.template(&list[1], scope, syntax, depth + 1);
                return;
            }
            if head == Some(if syntax { "unsyntax" } else { "unquote" })
                || head
                    == Some(if syntax {
                        "unsyntax-splicing"
                    } else {
                        "unquote-splicing"
                    })
            {
                if depth == 1 {
                    self.walk(&list[1], scope);
                } else {
                    self.template(&list[1], scope, syntax, depth - 1);
                }
                return;
            }
        }
        for child in &node.children {
            self.template(child, scope, syntax, depth);
        }
    }
}
fn symbol(node: &LocatedDatum) -> Option<&str> {
    if let Datum::Symbol(name) = &node.value {
        Some(name)
    } else {
        None
    }
}
fn elements(node: &LocatedDatum) -> &[LocatedDatum] {
    if let Datum::List(values, _) = &node.value {
        &node.children[..values.len()]
    } else {
        &[]
    }
}
