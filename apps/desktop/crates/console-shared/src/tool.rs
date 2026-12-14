//! Pure formatting and parsing helpers for tool-call UI.

use serde_json::Value;

const PATH_KEYS: [&str; 4] = ["path", "filePath", "targetFile", "absolutePath"];

// Scripts sometimes return JSON.stringify(text), so a display string can
// still carry quotes and escaped newlines. Decode one layer before showing it.
fn unwrap_json_string(text: &str) -> String {
    serde_json::from_str::<String>(text).unwrap_or_else(|_| text.to_owned())
}

/// Unwrap nested content envelopes and join the text payloads.
pub fn result_text(content: &Value) -> String {
    let mut content = content;
    while let Some(inner) = content.as_object().and_then(|object| object.get("content")) {
        content = inner;
    }
    if let Some(text) = content.as_str() {
        unwrap_json_string(text)
    } else if let Some(text) = content
        .as_object()
        .and_then(|object| object.get("text"))
        .and_then(Value::as_str)
    {
        unwrap_json_string(text)
    } else if let Some(items) = content.as_array() {
        items
            .iter()
            .filter_map(|item| {
                item.as_str().map(unwrap_json_string).or_else(|| {
                    item.as_object()
                        .and_then(|object| object.get("text"))
                        .and_then(Value::as_str)
                        .map(unwrap_json_string)
                })
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        serde_json::to_string_pretty(content).unwrap_or_else(|_| content.to_string())
    }
}

pub fn argument_path(arguments: &Value) -> Option<&str> {
    let object = arguments.as_object()?;
    PATH_KEYS
        .into_iter()
        .find_map(|key| object.get(key).and_then(Value::as_str))
}

pub fn parse_read_file_output(raw: &str) -> (String, String) {
    let lines: Vec<&str> = raw.lines().collect();
    let header_end = if lines.first().is_some_and(|line| line.starts_with("File:")) {
        lines
            .iter()
            .skip(1)
            .position(|line| line.is_empty())
            .filter(|end| *end > 0 && *end <= 6)
            .map(|end| end + 1)
    } else {
        None
    };
    let code = &lines[header_end.unwrap_or(0)..];
    let parsed: Vec<Option<(&str, &str)>> = code
        .iter()
        .map(|line| parse_line_number_and_code(line))
        .collect();
    if parsed.iter().filter(|line| line.is_some()).count() * 2 > code.len() {
        let numbers = parsed
            .iter()
            .map(|line| line.map_or("", |(number, _)| number))
            .collect::<Vec<_>>()
            .join("\n");
        let body = parsed
            .iter()
            .map(|line| line.map_or("", |(_, body)| body))
            .collect::<Vec<_>>()
            .join("\n");
        (numbers, body)
    } else {
        (
            (1..=code.len())
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
            code.join("\n"),
        )
    }
}

fn parse_line_number_and_code(line: &str) -> Option<(&str, &str)> {
    let start = line.len() - line.trim_start().len();
    let bytes = line.as_bytes();
    let mut end = start;
    while end < line.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == start || bytes.get(end) != Some(&b':') {
        return None;
    }
    let number = &line[start..end];
    end += 1;
    if bytes.get(end) == Some(&b' ') {
        end += 1;
    }
    Some((number, &line[end..]))
}
