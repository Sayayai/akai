use mod_api::text::{TextClick, TextStyle};
use mod_api::{Text, TextHover};

pub fn colored(msg: impl Into<String>, color: &str) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    Text::literal(msg).with_style(style)
}

pub fn non_italic(msg: impl Into<String>, color: &str) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    style.italic = Some(false);
    Text::literal(msg).with_style(style)
}

pub fn translatable_non_italic(
    key: impl Into<String>,
    fallback: impl Into<String>,
    args: Vec<Text>,
    color: &str,
) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    style.italic = Some(false);
    Text::translate_with_fallback(key, fallback, args).with_style(style)
}

pub fn prefixed(prefix: &str, msg: impl Into<String>, color: &str) -> Text {
    let mut root = colored(prefix, "gold");
    root = root.append(colored(msg, color));
    root
}

pub fn info(prefix: &str, msg: impl Into<String>) -> Text {
    prefixed(prefix, msg, "gray")
}

pub fn success(prefix: &str, msg: impl Into<String>) -> Text {
    prefixed(prefix, msg, "green")
}

pub fn warn(prefix: &str, msg: impl Into<String>) -> Text {
    prefixed(prefix, msg, "yellow")
}

pub fn error(prefix: &str, msg: impl Into<String>) -> Text {
    prefixed(prefix, msg, "red")
}

pub fn clickable_command(label: &str, color: &str, cmd: &str, hover_text: &str) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    style.bold = Some(true);
    style.click = Some(TextClick::RunCommand(cmd.to_owned()));
    style.hover = Some(TextHover::Text(Box::new(Text::literal(hover_text))));
    Text::literal(label).with_style(style)
}
