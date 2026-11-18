//! The one layout every email is drawn in: the site's logo or name, a card
//! with the message, its button and its list, and a footer saying why it
//! came, with the unsubscribe link where there is one. The wording is the
//! catalogs', in the recipient's language, so a site changes it with
//! message overrides (Polyglot); the layout is built into the binary.
//!
//! A message's body is plain text: paragraphs split by a blank line, lines
//! by a newline. In the HTML part a paragraph that is only the `{link}`
//! argument becomes the email's button, and `{link}` inside a sentence a
//! link; the plain-text part keeps the address where it is written.

use minijinja::value::Serde;
use minijinja::{Environment, Value};
use serde::Serialize;
use una_kernel::i18n::I18n;

use crate::{Brand, EmailClass, SendEmail};

/// Stands for the `{link}` argument in the HTML part, where it's drawn as
/// a button or a link. A private-use character no message contains.
const LINK: &str = "\u{E000}";

/// An email, ready for the transport.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// Where an email's footer links go.
pub(crate) struct Links {
    pub(crate) home: String,
    /// The web page that unsubscribes, when the email's class allows it.
    pub(crate) unsubscribe: Option<String>,
    /// The notification settings page, for notification emails.
    pub(crate) settings: Option<String>,
}

pub(crate) fn environment() -> anyhow::Result<Environment<'static>> {
    let mut env = Environment::new();
    env.add_template("layout.html", include_str!("../templates/layout.html"))?;
    env.add_template("layout.txt", include_str!("../templates/layout.txt"))?;
    Ok(env)
}

#[derive(Serialize)]
struct Part {
    text: String,
    href: Option<String>,
}

#[derive(Serialize)]
struct Item {
    text: String,
    href: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Block {
    Text { lines: Vec<Vec<Part>> },
    Items { items: Vec<Item> },
    Button { label: String, href: String },
}

#[derive(Serialize)]
struct Link {
    text: String,
    href: String,
}

/// `accent`'s text colour: white on a dark colour, near-black on a light
/// one, by its relative luminance (WCAG).
fn text_on(accent: &str) -> &'static str {
    let channel = |at: usize| {
        let value = u8::from_str_radix(accent.get(at..at + 2).unwrap_or("00"), 16).unwrap_or(0);
        let c = f64::from(value) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
    // White wins when its contrast is the larger of the two.
    if 1.05 / (luminance + 0.05) >= (luminance + 0.05) / 0.05 {
        "#ffffff"
    } else {
        "#18181b"
    }
}

fn valid_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Renders `email` in the layout.
pub(crate) fn render(
    env: &Environment<'static>,
    i18n: &I18n,
    brand: &Brand,
    email: &SendEmail,
    links: &Links,
) -> anyhow::Result<Rendered> {
    let locale = email.locale.as_str();
    let site = brand.name.as_str();
    let link = email.args.get("link").cloned();
    let args = |link_value: Option<&str>| -> Vec<(&str, String)> {
        let mut args: Vec<(&str, String)> = email
            .args
            .iter()
            .filter(|(k, _)| k.as_str() != "link")
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        if let Some(value) = link_value {
            args.push(("link", value.to_owned()));
        }
        args.push(("site", site.to_owned()));
        args
    };
    let translate = |key: &str, args: &[(&str, String)]| {
        let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
        i18n.translate(locale, key, &args)
    };
    let site_only = [("site", site.to_owned())];

    let subject = translate(
        &format!("{}.subject", email.template),
        &args(link.as_deref()),
    )
    .replace(['\r', '\n'], " ");
    let items: Vec<Item> = email
        .items
        .iter()
        .map(|item| {
            let mut args: Vec<(&str, String)> = item
                .args
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect();
            args.push(("site", site.to_owned()));
            Item {
                text: translate(&item.template, &args).replace(['\r', '\n'], " "),
                href: item.link.clone(),
            }
        })
        .collect();

    // Plain text: the body as written, the list before its link.
    let body = translate(&format!("{}.body", email.template), &args(link.as_deref()));
    let mut paragraphs: Vec<String> = body.split("\n\n").map(str::to_owned).collect();
    if !items.is_empty() {
        let list = items
            .iter()
            .map(|item| match &item.href {
                Some(href) => format!("- {}\n  {href}", item.text),
                None => format!("- {}", item.text),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let at = link
            .as_deref()
            .and_then(|l| paragraphs.iter().position(|p| p.trim() == l))
            .unwrap_or(paragraphs.len());
        paragraphs.insert(at, list);
    }
    let text_body = paragraphs.join("\n\n");

    // HTML: the same body with the link marked, then drawn.
    let marked = translate(
        &format!("{}.body", email.template),
        &args(link.as_ref().map(|_| LINK)),
    );
    let action_key = email
        .action
        .clone()
        .or_else(|| {
            let key = format!("{}.action", email.template);
            i18n.builtin_message(locale, &key).map(|_| key)
        })
        .unwrap_or_else(|| "mail.action.open".to_owned());
    let mut blocks: Vec<Block> = Vec::new();
    for paragraph in marked.split("\n\n") {
        let trimmed = paragraph.trim();
        if trimmed.is_empty() {
            continue;
        }
        match &link {
            Some(href) if trimmed == LINK => blocks.push(Block::Button {
                label: translate(&action_key, &site_only),
                href: href.clone(),
            }),
            _ => blocks.push(Block::Text {
                lines: trimmed
                    .split('\n')
                    .map(|line| {
                        let mut parts = Vec::new();
                        for (i, piece) in line.split(LINK).enumerate() {
                            if i > 0
                                && let Some(href) = &link
                            {
                                parts.push(Part {
                                    text: href.clone(),
                                    href: Some(href.clone()),
                                });
                            }
                            if !piece.is_empty() {
                                parts.push(Part {
                                    text: piece.to_owned(),
                                    href: None,
                                });
                            }
                        }
                        parts
                    })
                    .collect(),
            }),
        }
    }
    if !items.is_empty() {
        let at = blocks
            .iter()
            .position(|b| matches!(b, Block::Button { .. }))
            .unwrap_or(blocks.len());
        blocks.insert(at, Block::Items { items });
    }

    let footer = translate(
        match email.class {
            EmailClass::System => "mail.footer.system",
            EmailClass::Notification => "mail.footer.notification",
            EmailClass::News => "mail.footer.news",
        },
        &site_only,
    );
    let mut footer_links = Vec::new();
    if let Some(href) = &links.settings {
        footer_links.push(Link {
            text: translate("mail.footer.settings", &site_only),
            href: href.clone(),
        });
    }
    if let Some(href) = &links.unsubscribe {
        footer_links.push(Link {
            text: translate("mail.footer.unsubscribe", &site_only),
            href: href.clone(),
        });
    }
    let accent = if valid_color(&brand.accent) {
        brand.accent.as_str()
    } else {
        crate::DEFAULT_ACCENT
    };
    let html = env
        .get_template("layout.html")?
        .render(minijinja::context! {
            lang => locale,
            dir => i18n.direction(locale).as_str(),
            subject => &subject,
            site => site,
            home => &links.home,
            logo => Value::from(Serde(&brand.logo_url)),
            accent => accent,
            accent_text => text_on(accent),
            blocks => Value::from(Serde(&blocks)),
            fallback => translate("mail.action.fallback", &site_only),
            footer => &footer,
            links => Value::from(Serde(&footer_links)),
        })?;
    let text = env
        .get_template("layout.txt")?
        .render(minijinja::context! {
            body => text_body,
            footer => &footer,
            links => Value::from(Serde(&footer_links)),
        })?;
    Ok(Rendered {
        subject,
        text,
        html,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_text_follows_the_accent() {
        assert_eq!(text_on("#2563eb"), "#ffffff");
        assert_eq!(text_on("#000000"), "#ffffff");
        assert_eq!(text_on("#ffffff"), "#18181b");
        assert_eq!(text_on("#facc15"), "#18181b");
    }
}
