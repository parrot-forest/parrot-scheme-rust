use parrot_scheme_rust::{
    Cancellation, DatumReader, Error, ErrorKind, Limits, ResourceLimits, Result,
};

const MAX_OUTPUT: usize = 1 << 20;

// 编辑器扫描沿用 JVM Character.isWhitespace；Scheme 词法由 Reader 校验。
pub(crate) fn editor_whitespace(character: char) -> bool {
    matches!(
        character,
        '\u{9}'..='\u{d}'
            | '\u{1c}'..='\u{20}'
            | '\u{1680}'
            | '\u{2000}'..='\u{2006}'
            | '\u{2008}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

fn parse(name: &str, source: &str) -> Result<()> {
    let limits = Limits {
        source_bytes: 1 << 20,
        resources: ResourceLimits {
            allocation_bytes: 32 << 20,
            source_bytes: 2 << 20,
            snapshot_bytes: 0,
            work_units: 20_000_000,
        },
        ..Default::default()
    };
    DatumReader::with_resources(name, source, limits, Cancellation::try_new()?)?.read_all()?;
    Ok(())
}

/// 保留词元、注释和物理换行，仅调整非字符串及非块注释行的前导缩进。
pub fn format_source(name: &str, source: &str) -> Result<String> {
    parse(name, source)?;
    let chars: Vec<_> = source.chars().collect();
    let mut output = String::with_capacity(source.len().min(MAX_OUTPUT));
    let mut output_units = 0;
    let (mut depth, mut block) = (0usize, 0usize);
    let (mut string, mut escaped) = (false, false);
    let mut start = 0;
    while start < chars.len() {
        let mut end = start;
        while end < chars.len() && !matches!(chars[end], '\r' | '\n' | '\u{85}' | '\u{2028}') {
            end += 1;
        }
        let mut body = start;
        while body < end && matches!(chars[body], ' ' | '\t') {
            body += 1;
        }
        if string || block > 0 {
            output_units += chars[start..end]
                .iter()
                .map(|c| c.len_utf16())
                .sum::<usize>();
            output.extend(&chars[start..end]);
        } else if body < end {
            let closing = chars[body..end]
                .iter()
                .take_while(|c| matches!(c, ')' | ']'))
                .count();
            let spaces = depth.saturating_sub(closing) * 2;
            output_units += spaces
                + chars[body..end]
                    .iter()
                    .map(|c| c.len_utf16())
                    .sum::<usize>();
            output.extend(core::iter::repeat_n(' ', spaces));
            output.extend(&chars[body..end]);
        }
        let mut i = start;
        while i < end {
            let ch = chars[i];
            let next = chars.get(i + 1).copied().filter(|_| i + 1 < end);
            if string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    string = false;
                }
            } else if block > 0 {
                if ch == '#' && next == Some('|') {
                    block += 1;
                    i += 1;
                } else if ch == '|' && next == Some('#') {
                    block -= 1;
                    i += 1;
                }
            } else if ch == ';' {
                break;
            } else if ch == '#' && next == Some('|') {
                block += 1;
                i += 1;
            } else if ch == '"' {
                string = true;
            } else if ch == '#' && next == Some('\\') {
                i += 2;
                while i + 1 < end
                    && !editor_whitespace(chars[i + 1])
                    && !matches!(chars[i + 1], '(' | ')' | '[' | ']' | '"' | ';')
                {
                    i += 1;
                }
            } else if matches!(ch, '(' | '[') {
                depth += 1;
            } else if matches!(ch, ')' | ']') {
                depth = depth.saturating_sub(1);
            }
            i += 1;
        }
        if end < chars.len() {
            let newline = chars[end];
            end += 1;
            output.push(newline);
            output_units += 1;
            if newline == '\r' && chars.get(end).is_some_and(|c| matches!(c, '\n' | '\u{85}')) {
                output.push(chars[end]);
                output_units += 1;
                end += 1;
            }
            if string {
                escaped = false;
            }
        }
        if output_units > MAX_OUTPUT {
            return Err(Error::new(
                ErrorKind::Resource,
                "Formatted source exceeds tool size limit",
            ));
        }
        start = end;
    }
    parse(name, &output)?;
    Ok(output)
}
