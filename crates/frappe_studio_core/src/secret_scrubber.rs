//! Redacts known secrets (MariaDB root passwords, site admin passwords) from log lines and errors.

const REDACTED: &str = "[REDACTED]";

pub fn scrub_secrets(text: &str, secrets: &[&str]) -> String {
    let mut non_empty: Vec<&str> = secrets
        .iter()
        .copied()
        .filter(|secret| !secret.is_empty())
        .collect();
    // Replace longer secrets first so a shorter substring never leaves a partial leak.
    non_empty.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    non_empty.dedup();

    let mut result = text.to_string();
    for secret in non_empty {
        if result.contains(secret) {
            result = result.replace(secret, REDACTED);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_overlapping_and_repeated_secrets() {
        let input = "bench new-site --mariadb-root-password supersecretpass --admin-password super";
        let scrubbed = scrub_secrets(input, &["super", "supersecretpass", ""]);
        assert_eq!(
            scrubbed,
            "bench new-site --mariadb-root-password [REDACTED] --admin-password [REDACTED]"
        );
        assert!(!scrubbed.contains("super"));
    }

    #[test]
    fn leaves_text_unchanged_without_secrets() {
        assert_eq!(scrub_secrets("plain output", &[]), "plain output");
        assert_eq!(scrub_secrets("plain output", &[""]), "plain output");
    }
}
