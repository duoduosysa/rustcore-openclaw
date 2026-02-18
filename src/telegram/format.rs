/// Convert Markdown text to Telegram HTML format.
/// Telegram doesn't support standard Markdown fully; we convert to HTML.
/// Matches TypeScript `src/telegram/format.ts`.
pub fn markdown_to_telegram_html(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        // Code blocks: ```...```
        if i + 2 < len && chars[i] == '`' && chars[i + 1] == '`' && chars[i + 2] == '`' {
            i += 3;
            // Skip optional language tag on first line
            while i < len && chars[i] != '\n' && chars[i] != '`' {
                i += 1;
            }
            if i < len && chars[i] == '\n' {
                i += 1;
            }
            let start = i;
            while i + 2 < len && !(chars[i] == '`' && chars[i + 1] == '`' && chars[i + 2] == '`') {
                i += 1;
            }
            let code: String = chars[start..i].iter().collect();
            result.push_str(&format!("<pre>{}</pre>", escape_html(&code)));
            if i + 2 < len {
                i += 3;
            }
            continue;
        }

        // Inline code: `...`
        if chars[i] == '`' {
            i += 1;
            let start = i;
            while i < len && chars[i] != '`' {
                i += 1;
            }
            let code: String = chars[start..i].iter().collect();
            result.push_str(&format!("<code>{}</code>", escape_html(&code)));
            if i < len {
                i += 1;
            }
            continue;
        }

        // Bold: **...**
        if i + 1 < len && chars[i] == '*' && chars[i + 1] == '*' {
            i += 2;
            let start = i;
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '*') {
                i += 1;
            }
            let bold: String = chars[start..i].iter().collect();
            result.push_str(&format!("<b>{}</b>", escape_html(&bold)));
            if i + 1 < len {
                i += 2;
            }
            continue;
        }

        // Italic: *...*  (single asterisk, not double)
        if chars[i] == '*' && (i + 1 >= len || chars[i + 1] != '*') {
            i += 1;
            let start = i;
            while i < len && chars[i] != '*' {
                i += 1;
            }
            let italic: String = chars[start..i].iter().collect();
            result.push_str(&format!("<i>{}</i>", escape_html(&italic)));
            if i < len {
                i += 1;
            }
            continue;
        }

        // Regular character — escape HTML entities
        match chars[i] {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            c => result.push(c),
        }
        i += 1;
    }

    result
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_conversion() {
        assert_eq!(markdown_to_telegram_html("**bold**"), "<b>bold</b>");
    }

    #[test]
    fn italic_conversion() {
        assert_eq!(markdown_to_telegram_html("*italic*"), "<i>italic</i>");
    }

    #[test]
    fn inline_code_conversion() {
        assert_eq!(markdown_to_telegram_html("`code`"), "<code>code</code>");
    }

    #[test]
    fn code_block_conversion() {
        let input = "```rust\nfn main() {}\n```";
        let output = markdown_to_telegram_html(input);
        assert!(output.contains("<pre>"));
        assert!(output.contains("fn main()"));
        assert!(output.contains("</pre>"));
    }

    #[test]
    fn plain_text_preserved() {
        assert_eq!(markdown_to_telegram_html("hello world"), "hello world");
    }

    #[test]
    fn html_entities_escaped() {
        assert_eq!(markdown_to_telegram_html("a < b & c > d"), "a &lt; b &amp; c &gt; d");
    }

    #[test]
    fn mixed_formatting() {
        let input = "Hello **world**, this is `code` and *italic*";
        let output = markdown_to_telegram_html(input);
        assert!(output.contains("<b>world</b>"));
        assert!(output.contains("<code>code</code>"));
        assert!(output.contains("<i>italic</i>"));
    }
}
