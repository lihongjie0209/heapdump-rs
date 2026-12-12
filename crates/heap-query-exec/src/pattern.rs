use crate::ExecutionError;
use regex::{Regex, RegexBuilder};

pub(crate) fn sql_like(pattern: &str) -> Result<Regex, ExecutionError> {
    let mut expression = String::from("\\A(?:");
    for ch in pattern.chars() {
        match ch {
            '%' => expression.push_str("(?s:.*)"),
            '_' => expression.push_str("(?s:.)"),
            _ => expression.push_str(&regex::escape(&ch.to_string())),
        }
    }
    expression.push_str(")\\z");
    compile(&expression)
}

pub(crate) fn mat_regex(pattern: &str) -> Result<Regex, ExecutionError> {
    if ["++", "*+", "?+", "}+"]
        .iter()
        .any(|part| pattern.contains(part))
    {
        return Err(ExecutionError::unsupported(
            "Java regex possessive quantifiers are unsupported",
        ));
    }
    // This explicit subset preserves Java's default ASCII predefined classes and
    // line terminators, rather than silently using Rust regex Unicode defaults.
    let mut expression = String::from("\\A(?:");
    let pattern = if pattern.trim().is_empty() {
        ""
    } else {
        pattern
    };
    let mut chars = pattern.chars().peekable();
    let mut in_class = false;
    while let Some(ch) = chars.next() {
        match ch {
            '(' if chars.peek() == Some(&'?') => {
                return Err(ExecutionError::unsupported(
                    "Java regex flags/lookaround/special groups are not supported",
                ));
            }
            '[' if !in_class && chars.peek() == Some(&']') => {
                chars.next();
                expression.push_str("\\[\\]");
            }
            '$' if chars.peek().is_some() && !in_class => expression.push_str("\\$"),
            '[' => {
                if in_class {
                    return Err(ExecutionError::unsupported(
                        "nested Java regex character classes are unsupported",
                    ));
                }
                in_class = true;
                expression.push(ch);
            }
            ']' => {
                in_class = false;
                expression.push(ch);
            }
            '&' if in_class => {
                return Err(ExecutionError::unsupported(
                    "Java regex class intersection is unsupported",
                ));
            }
            '.' if !in_class => expression.push_str("[^\\n\\r\\x{0085}\\x{2028}\\x{2029}]"),
            '\\' => {
                let escaped = chars
                    .next()
                    .ok_or_else(|| ExecutionError::unsupported("unterminated regex escape"))?;
                let replacement = match escaped {
                    'd' => {
                        if in_class {
                            "0-9"
                        } else {
                            "[0-9]"
                        }
                    }
                    'w' => {
                        if in_class {
                            "a-zA-Z_0-9"
                        } else {
                            "[a-zA-Z_0-9]"
                        }
                    }
                    's' => {
                        if in_class {
                            " \\t\\n\\x0B\\f\\r"
                        } else {
                            "[ \\t\\n\\x0B\\f\\r]"
                        }
                    }
                    'D' if !in_class => "[^0-9]",
                    'W' if !in_class => "[^a-zA-Z_0-9]",
                    'S' if !in_class => "[^ \\t\\n\\x0B\\f\\r]",
                    'n' => "\\n",
                    'r' => "\\r",
                    't' => "\\t",
                    'f' => "\\f",
                    '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '$'
                    | '\\' | '-' => {
                        expression.push('\\');
                        expression.push(escaped);
                        continue;
                    }
                    _ => {
                        return Err(ExecutionError::unsupported(
                            "unsupported Java regex escape; no approximate match performed",
                        ));
                    }
                };
                expression.push_str(replacement);
            }
            _ => expression.push(ch),
        }
    }
    expression.push_str(")\\z");
    compile(&expression)
}
fn compile(expression: &str) -> Result<Regex, ExecutionError> {
    RegexBuilder::new(expression)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .map_err(|e| {
            ExecutionError::unsupported(format!("unsupported/invalid regular expression: {e}"))
        })
}
