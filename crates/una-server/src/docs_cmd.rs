//! `una docs`: the guides a site author needs, as they were at this binary's
//! version, readable offline.

use std::io::{ErrorKind, Write as _};

use anyhow::Context as _;

use crate::upgrade::UPGRADE_DOC;

pub(crate) struct Topic {
    pub(crate) name: &'static str,
    about: &'static str,
    text: &'static str,
}

/// Each file is also let into both Docker build contexts (`.dockerignore`
/// and `examples/site/Dockerfile.dockerignore`), which leave `docs/` out.
pub(crate) const TOPICS: &[Topic] = &[
    Topic {
        name: "code-style",
        about: "How handlers, inputs, tests and comments read",
        text: include_str!("../../../docs/code-style.md"),
    },
    Topic {
        name: "access-model",
        about: "Member and Studio roles, permissions, sensitive data and the audit log",
        text: include_str!("../../../docs/access-model.md"),
    },
    Topic {
        name: "sync-design",
        about: "Prebuilt feeds, the change stream and local-first clients",
        text: include_str!("../../../docs/sync-design.md"),
    },
    Topic {
        name: "upgrade",
        about: "Migrating a live database, and what each release asks of a site",
        text: UPGRADE_DOC,
    },
    Topic {
        name: "api-changelog",
        about: "What changed for clients of the API and the WebSocket",
        text: include_str!("../../../docs/api-changelog.md"),
    },
];

pub(crate) fn run(topic: Option<&str>) -> anyhow::Result<()> {
    let text = match topic {
        Some(name) => TOPICS
            .iter()
            .find(|t| t.name == name)
            .with_context(|| format!("no topic `{name}`"))?
            .text
            .to_owned(),
        None => index(),
    };
    match std::io::stdout().write_all(text.as_bytes()) {
        // `una docs upgrade | head` closes the pipe early.
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(()),
        done => done.context("printing"),
    }
}

fn index() -> String {
    let mut out = format!(
        "una-rs {} guides. Print one with `docs <topic>`:\n\n",
        env!("CARGO_PKG_VERSION")
    );
    for topic in TOPICS {
        out.push_str(&format!("  {:<14}  {}\n", topic.name, topic.about));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn every_topic_is_its_file_and_is_listed() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        for topic in TOPICS {
            let file = docs.join(format!("{}.md", topic.name));
            let on_disk = std::fs::read_to_string(&file)
                .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            assert_eq!(topic.text, on_disk, "{}", topic.name);
            assert!(index().contains(topic.name), "{}", topic.name);
        }
    }

    /// The image is built on main, not on every pull request, so a topic
    /// left out of its context would only fail after the merge.
    #[test]
    fn docker_builds_get_every_embedded_doc() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for file in [".dockerignore", "examples/site/Dockerfile.dockerignore"] {
            let ignore = std::fs::read_to_string(root.join(file)).expect(file);
            for topic in TOPICS {
                let line = format!("!docs/{}.md", topic.name);
                assert!(ignore.lines().any(|l| l == line), "{file} needs `{line}`");
            }
        }
    }
}
