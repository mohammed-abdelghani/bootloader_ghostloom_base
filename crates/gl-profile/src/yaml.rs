//! Minimal YAML-subset parser for Device Profiles (docs/06-device-profile-reference.md–).
//!
//! Supports exactly what profiles use: block mappings, block sequences,
//! single-line flow mappings/sequences (`{a: b, c: d}`, `[a, b]`), and scalars
//! (quoted strings, decimal/hex ints, sizes like `1GiB`, percents `25%`,
//! explicit booleans). Comments are captured so `UNVERIFIED` tags reach the
//! lint (L-013).
//!
//! YAML 1.1 pitfall guard (docs/06-device-profile-reference.md): bare `on/off/yes/no` are rejected as
//! values — booleans must be written `true`/`false` and enum words spelled out
//! (`enabled`/`disabled`/`unknown`).

use std::string::String;
use std::vec::Vec;

pub use crate::value::Value;

/// Parse error with the 1-based source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    pub line: usize,
    pub message: String,
}

impl core::fmt::Display for YamlError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::write!(f, "yaml line {}: {}", self.line, self.message)
    }
}

/// A source line after tokenization.
#[derive(Debug, Clone)]
struct Line {
    indent: usize,
    content: String,
    comment: Option<String>,
    num: usize,
}

/// Parse result: root value (a map) + keys flagged UNVERIFIED.
#[derive(Debug, Clone)]
pub struct ParsedYaml {
    pub root: Value,
    /// Profile key paths whose line comment contains `UNVERIFIED`.
    pub unverified: Vec<String>,
}

pub fn parse(src: &str) -> Result<ParsedYaml, YamlError> {
    let lines = tokenize(src)?;
    if lines.is_empty() {
        return Err(YamlError {
            line: 1,
            message: String::from("empty document"),
        });
    }
    let root_indent = lines[0].indent;
    let mut pos = 0usize;
    let mut unverified = Vec::new();
    let root = parse_block(&lines, &mut pos, root_indent, "", &mut unverified)?;
    if pos != lines.len() {
        return Err(YamlError {
            line: lines[pos].num,
            message: String::from("unexpected content (check indentation)"),
        });
    }
    Ok(ParsedYaml { root, unverified })
}

fn tokenize(src: &str) -> Result<Vec<Line>, YamlError> {
    let mut out = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let (content, comment) = split_comment(raw);
        let trimmed = content.trim_end();
        let indent = trimmed.len() - trimmed.trim_start_matches(' ').len();
        if trimmed.trim_start_matches(' ').contains('\t') {
            return Err(YamlError {
                line: i + 1,
                message: String::from("tabs are not allowed"),
            });
        }
        let body = trimmed.trim_start_matches(' ').to_string();
        if body.is_empty() {
            continue;
        }
        out.push(Line {
            indent,
            content: body,
            comment,
            num: i + 1,
        });
    }
    Ok(out)
}

/// Split `key: value # comment` — `#` starts a comment at line start or after
/// whitespace, never inside double quotes.
fn split_comment(raw: &str) -> (&str, Option<String>) {
    let bytes = raw.as_bytes();
    let mut in_quote = false;
    let mut cut = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' => in_quote = !in_quote,
            b'#' if !in_quote && (i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') => {
                cut = Some(i);
                break;
            }
            _ => {}
        }
    }
    match cut {
        Some(i) => (&raw[..i], Some(raw[i + 1..].trim().to_string())),
        None => (raw, None),
    }
}

fn parse_block(
    lines: &[Line],
    pos: &mut usize,
    indent: usize,
    path: &str,
    unverified: &mut Vec<String>,
) -> Result<Value, YamlError> {
    if *pos >= lines.len() {
        return Err(YamlError {
            line: lines.last().map(|l| l.num).unwrap_or(1),
            message: String::from("unexpected end"),
        });
    }
    if lines[*pos].content == "-" || lines[*pos].content.starts_with("- ") {
        parse_seq(lines, pos, indent, path, unverified)
    } else {
        parse_map(lines, pos, indent, path, unverified)
    }
}

fn parse_map(
    lines: &[Line],
    pos: &mut usize,
    indent: usize,
    path: &str,
    unverified: &mut Vec<String>,
) -> Result<Value, YamlError> {
    let mut map = Vec::new();
    while *pos < lines.len() && lines[*pos].indent == indent {
        let line = &lines[*pos];
        let num = line.num;
        let colon = find_key_colon(&line.content).ok_or_else(|| YamlError {
            line: num,
            message: String::from("expected 'key:'"),
        })?;
        let key = line.content[..colon].trim().to_string();
        if key.is_empty() {
            return Err(YamlError {
                line: num,
                message: String::from("empty key"),
            });
        }
        let rest = line.content[colon + 1..].trim().to_string();
        let child_path = format!("{path}/{key}");
        if rest.is_empty() {
            *pos += 1;
            if *pos < lines.len() && lines[*pos].indent > indent {
                let v = parse_block(lines, pos, lines[*pos].indent, &child_path, unverified)?;
                map.push((key, v));
            } else {
                return Err(YamlError {
                    line: num,
                    message: String::from("key with no value"),
                });
            }
        } else {
            let v = parse_flow(&rest, num)?;
            map.push((key, v));
            if let Some(c) = &line.comment
                && c.contains("UNVERIFIED")
            {
                unverified.push(child_path);
            }
            *pos += 1;
            // flow value followed by a deeper block is not supported
            if *pos < lines.len() && lines[*pos].indent > indent {
                return Err(YamlError {
                    line: lines[*pos].num,
                    message: String::from("unexpected deeper line after inline value"),
                });
            }
        }
    }
    Ok(Value::Map(map))
}

fn parse_seq(
    lines: &[Line],
    pos: &mut usize,
    indent: usize,
    path: &str,
    unverified: &mut Vec<String>,
) -> Result<Value, YamlError> {
    let mut items = Vec::new();
    while *pos < lines.len()
        && lines[*pos].indent == indent
        && (lines[*pos].content == "-" || lines[*pos].content.starts_with("- "))
    {
        let item_line = &lines[*pos];
        let num = item_line.num;
        let rest = item_line.content[1..].trim_start().to_string();
        // continuation lines of this item: any line deeper than the seq indent
        let mut item_end = *pos + 1;
        while item_end < lines.len() && lines[item_end].indent > indent {
            item_end += 1;
        }
        if rest.is_empty() {
            // "- " alone: item is the sub-block
            if item_end == *pos + 1 {
                return Err(YamlError {
                    line: num,
                    message: String::from("sequence item with no content"),
                });
            }
            let inner_indent = lines[*pos + 1].indent;
            let mut sub = *pos + 1;
            let v = parse_block(lines, &mut sub, inner_indent, path, unverified)?;
            items.push(v);
        } else if rest.starts_with('{') || rest.starts_with('[') {
            // flow map/seq item on one line
            items.push(parse_flow(&rest, num)?);
            if let Some(c) = &item_line.comment
                && c.contains("UNVERIFIED")
            {
                unverified.push(format!("{path}[{}]", items.len() - 1));
            }
        } else if find_key_colon(&rest).is_some() {
            // item is a mapping whose first entry sits inline after "- "
            let cont_indent = lines
                .get(*pos + 1)
                .filter(|l| l.indent > indent && item_end > *pos + 1)
                .map(|l| l.indent)
                .unwrap_or(indent + 2);
            let mut tmp = Vec::with_capacity(1 + (item_end - *pos - 1));
            tmp.push(Line {
                indent: cont_indent,
                content: rest,
                comment: item_line.comment.clone(),
                num,
            });
            tmp.extend_from_slice(&lines[*pos + 1..item_end]);
            let mut tpos = 0usize;
            let v = parse_map(&tmp, &mut tpos, cont_indent, path, unverified)?;
            items.push(v);
        } else {
            // scalar / flow item
            let v = parse_flow(&rest, num)?;
            items.push(v);
            if let Some(c) = &item_line.comment
                && c.contains("UNVERIFIED")
            {
                unverified.push(format!("{path}[{}]", items.len() - 1));
            }
        }
        *pos = item_end;
    }
    Ok(Value::Seq(items))
}

/// The colon that ends a key: first `:` at end-of-line or followed by space,
/// outside quotes.
fn find_key_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_quote = false;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' => in_quote = !in_quote,
            b':' if !in_quote && (i + 1 == bytes.len() || bytes[i + 1] == b' ') => return Some(i),
            _ => {}
        }
    }
    None
}

fn parse_flow(s: &str, line: usize) -> Result<Value, YamlError> {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
        let mut map = Vec::new();
        for part in split_top(inner, line)? {
            let colon = find_key_colon(&part).ok_or_else(|| YamlError {
                line,
                message: String::from("expected 'k: v' in flow map"),
            })?;
            let k = part[..colon].trim().to_string();
            let v = parse_flow(part[colon + 1..].trim(), line)?;
            map.push((k, v));
        }
        return Ok(Value::Map(map));
    }
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let mut seq = Vec::new();
        for part in split_top(inner, line)? {
            seq.push(parse_flow(&part, line)?);
        }
        return Ok(Value::Seq(seq));
    }
    parse_scalar(s, line)
}

/// Split by top-level commas (depth of `{`/`[` tracked, quotes respected).
fn split_top(s: &str, line: usize) -> Result<Vec<String>, YamlError> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut in_quote = false;
    let mut start = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'"' => in_quote = !in_quote,
            b'{' | b'[' if !in_quote => depth += 1,
            b'}' | b']' if !in_quote => depth -= 1,
            b',' if !in_quote && depth == 0 => {
                parts.push(s[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(YamlError {
            line,
            message: String::from("unbalanced flow brackets"),
        });
    }
    let last = s[start..].trim();
    if !last.is_empty() || !parts.is_empty() {
        parts.push(last.to_string());
    }
    Ok(parts)
}

fn parse_scalar(s: &str, line: usize) -> Result<Value, YamlError> {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        return Ok(Value::Str(s[1..s.len() - 1].to_string()));
    }
    match s {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        // YAML 1.1 pitfall: these parse as booleans in many parsers — reject
        // so profiles must spell words out explicitly (docs/06-device-profile-reference.md).
        "on" | "off" | "yes" | "no" | "On" | "Off" | "Yes" | "No" | "ON" | "OFF" | "YES" | "NO" => {
            return Err(YamlError {
                line,
                message: String::from(
                    "bare on/off/yes/no are forbidden — write true/false or an explicit word (docs/06-device-profile-reference.md)",
                ),
            });
        }
        _ => {}
    }
    if let Some(p) = s.strip_suffix('%') {
        if let Ok(n) = p.parse::<u8>() {
            return Ok(Value::Percent(n));
        }
        return Err(YamlError {
            line,
            message: String::from("bad percent"),
        });
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if let Ok(n) = u64::from_str_radix(hex, 16) {
            return Ok(Value::Int(n));
        }
        return Err(YamlError {
            line,
            message: String::from("bad hex int"),
        });
    }
    // size with binary suffix
    for (suffix, mult) in [
        ("GiB", 1u64 << 30),
        ("MiB", 1 << 20),
        ("KiB", 1 << 10),
        ("B", 1),
    ] {
        if let Some(num) = s.strip_suffix(suffix) {
            return parse_size(num, mult, line);
        }
    }
    if let Ok(n) = s.parse::<u64>() {
        return Ok(Value::Int(n));
    }
    Ok(Value::Str(s.to_string()))
}

fn parse_size(num: &str, mult: u64, line: usize) -> Result<Value, YamlError> {
    if let Some(dot) = num.find('.') {
        let whole = num[..dot].parse::<u64>().map_err(|_| YamlError {
            line,
            message: String::from("bad size"),
        })?;
        let frac_str = &num[dot + 1..];
        let frac = frac_str.parse::<u64>().map_err(|_| YamlError {
            line,
            message: String::from("bad size"),
        })?;
        let den = 10u64.checked_pow(frac_str.len() as u32).ok_or(YamlError {
            line,
            message: String::from("bad size"),
        })?;
        let bytes = whole
            .checked_mul(mult)
            .and_then(|w| {
                w.checked_add(
                    frac.checked_mul(mult)
                        .and_then(|f| f.checked_div(den))
                        .unwrap_or(0),
                )
            })
            .ok_or(YamlError {
                line,
                message: String::from("size overflow"),
            })?;
        Ok(Value::Size(bytes))
    } else {
        let whole = num.parse::<u64>().map_err(|_| YamlError {
            line,
            message: String::from("bad size"),
        })?;
        let bytes = whole.checked_mul(mult).ok_or(YamlError {
            line,
            message: String::from("size overflow"),
        })?;
        Ok(Value::Size(bytes))
    }
}
