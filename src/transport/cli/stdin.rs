use super::*;

// ── shared ───────────────────────────────────────────────────────────

/// A value given as `-` is read from stdin, trailing newlines dropped.
///
/// For text that came from somewhere else — a task's title, the reason a start failed, a
/// comment typed on the board. On a command line it has to be quoted, and whatever quote is
/// chosen, the text can close it and run the rest as shell. Written to a file by the agent's
/// file tool and redirected in, it never passes through the shell at all.
pub(super) fn dash_is_stdin(value: &str) -> Result<String, String> {
    if value != "-" {
        return Ok(value.to_string());
    }
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("cannot read stdin: {e}"))?;
    Ok(buf.trim_end_matches(['\n', '\r']).to_string())
}

/// `--chat-line`, `-` read from stdin.
pub(super) fn read_chat_line(line: Option<&str>) -> Result<Option<String>, String> {
    line.map(dash_is_stdin).transpose()
}

/// `--chat-line` where stdin is also where the body comes from without `--body`: `-` is refused
/// there, since one stream cannot be both.
pub(super) fn chat_line_beside_body(
    line: Option<&str>,
    body: Option<&str>,
) -> Result<Option<String>, String> {
    if line == Some("-") && body.is_none_or(|body| body == "-") {
        return Err("--chat-line - needs --body: stdin is where the body comes from".to_string());
    }
    read_chat_line(line)
}

/// The message body, from the flag or from stdin. Long reports do not belong on a command
/// line, and the two ways in should behave identically.
pub(super) fn read_body(body: Option<&str>) -> Result<String, String> {
    let body = match body {
        // `-` is stdin, as `task add --help` says and as most tools read it. Taken literally
        // it became a body of one dash, and the card's title with it.
        Some(body) if body != "-" => body.to_string(),
        _ => {
            let mut buf = String::new();
            std::io::stdin()
                .read_to_string(&mut buf)
                .map_err(|e| format!("cannot read stdin: {e}"))?;
            buf
        }
    };
    if body.trim().is_empty() {
        return Err("the body is empty: pass it with --body or on stdin".to_string());
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_line_from_stdin_is_refused_where_stdin_is_the_body() {
        for body in [None, Some("-")] {
            let err = chat_line_beside_body(Some("-"), body).unwrap_err();
            assert!(err.contains("--body"), "{err}");
        }
        assert_eq!(
            chat_line_beside_body(Some("hi"), None).unwrap().as_deref(),
            Some("hi")
        );
        assert_eq!(chat_line_beside_body(None, None).unwrap(), None);
    }
}
