//! Deterministic zero-LLM token estimator for prompt-catalog budgets.

use serde::{Deserialize, Serialize};

/// Token estimate for a skill or artifact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenEstimate {
    /// Approximate tokens injected into the system prompt catalog on every turn (`name` + `description`).
    pub catalog_tokens: u64,
    /// Approximate tokens when the full `SKILL.md` body is loaded.
    pub body_tokens: u64,
    /// Total bundle text size in bytes (excluding binary files).
    pub bundle_bytes: u64,
}

/// Estimates token count deterministically without calling an LLM (~4 UTF-8 bytes/token).
#[must_use]
pub fn estimate_text_tokens(text: &str) -> u64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let char_est = (trimmed.chars().count() as u64).div_ceil(4);
    let word_est = (trimmed.split_whitespace().count() as u64 * 13).div_ceil(10);
    char_est.max(word_est)
}

/// Estimates prompt-catalog overhead and full body tokens for an artifact.
#[must_use]
pub fn estimate_artifact_tokens(
    name: &str,
    description: &str,
    body_text: &str,
    bundle_bytes: u64,
) -> TokenEstimate {
    // Typical harness catalog entry wraps `- name: description` with ~6 structural tokens.
    let catalog_tokens = if name.is_empty() && description.is_empty() {
        0
    } else {
        estimate_text_tokens(name) + estimate_text_tokens(description) + 6
    };
    let body_tokens = estimate_text_tokens(body_text);
    TokenEstimate {
        catalog_tokens,
        body_tokens,
        bundle_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimator_is_monotonic_and_nonzero() {
        let small = estimate_artifact_tokens("demo", "Short desc", "# Hi", 4);
        let big = estimate_artifact_tokens(
            "demo",
            "A significantly longer skill description explaining several workflows",
            "# Hi\n\nLots of extra instructions here.",
            42,
        );
        assert!(small.catalog_tokens > 0);
        assert!(big.catalog_tokens > small.catalog_tokens);
        assert!(big.body_tokens > small.body_tokens);
    }
}
