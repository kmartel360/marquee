use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use anyhow::Result;
use regex::Regex;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::db::entities::release_profiles;

const MAX_REGEX_CACHE_ENTRIES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ReleaseProfileRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub required: Vec<String>,
    pub ignored: Vec<String>,
    pub indexer_id: Option<String>,
    pub tags: Vec<String>,
}

impl ReleaseProfileRule {
    pub fn from_model(m: release_profiles::Model) -> Self {
        Self {
            id: m.id,
            name: m.name,
            enabled: m.enabled,
            required: serde_json::from_str(&m.required_json).unwrap_or_default(),
            ignored: serde_json::from_str(&m.ignored_json).unwrap_or_default(),
            indexer_id: m.indexer_id.filter(|s| !s.trim().is_empty()),
            tags: serde_json::from_str(&m.tags_json).unwrap_or_default(),
        }
    }
}

pub async fn load_enabled_release_profiles(
    db: &DatabaseConnection,
) -> Result<Vec<ReleaseProfileRule>> {
    let rows = release_profiles::Entity::find()
        .filter(release_profiles::Column::Enabled.eq(true))
        .order_by_asc(release_profiles::Column::Name)
        .all(db)
        .await?;
    Ok(rows.into_iter().map(ReleaseProfileRule::from_model).collect())
}

/// Normalize and deduplicate a list of terms (trimming whitespace and dropping blanks).
pub fn normalize_terms(terms: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in terms {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Validate a single release profile term. If written as `/pattern/[flags]`, verify the regex compiles.
pub fn validate_term(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if let Some((pattern, case_sensitive)) = parse_regex_literal(trimmed) {
        let full = if case_sensitive {
            pattern.to_string()
        } else {
            format!("(?i){pattern}")
        };
        Regex::new(&full).map_err(|e| format!("Invalid regex term `{trimmed}`: {e}"))?;
    }
    Ok(())
}

fn parse_regex_literal(term: &str) -> Option<(&str, bool)> {
    if !term.starts_with('/') || term.len() < 3 {
        return None;
    }
    let last_slash = term.rfind('/')?;
    if last_slash == 0 {
        return None;
    }
    let pattern = &term[1..last_slash];
    let flags = &term[last_slash + 1..];
    if pattern.is_empty() {
        return None;
    }
    // Only treat as regex literal if trailing flags are valid regex flag characters
    if !flags
        .chars()
        .all(|c| matches!(c, 'i' | 'c' | 'm' | 's' | 'u' | 'g'))
    {
        return None;
    }
    let case_sensitive = flags.contains('c') && !flags.contains('i');
    Some((pattern, case_sensitive))
}

fn cached_regex(pattern: &str) -> Option<Regex> {
    static CACHE: OnceLock<RwLock<HashMap<String, Option<Regex>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));

    if let Ok(guard) = cache.read()
        && let Some(entry) = guard.get(pattern)
    {
        return entry.clone();
    }

    let compiled = Regex::new(pattern).ok();
    if let Ok(mut guard) = cache.write() {
        if guard.len() >= MAX_REGEX_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(pattern.to_string(), compiled.clone());
    }
    compiled
}

/// Match a release title against a single Release Profile term.
/// Supports `/regex/` or `/regex/i` (case-insensitive by default, `/regex/c` for case-sensitive)
/// as well as plain case-insensitive substring terms.
pub fn term_matches(title: &str, raw_term: &str) -> bool {
    let trimmed = raw_term.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some((pattern, case_sensitive)) = parse_regex_literal(trimmed) {
        let full = if case_sensitive {
            pattern.to_string()
        } else {
            format!("(?i){pattern}")
        };
        return cached_regex(&full).is_some_and(|re| re.is_match(title));
    }
    title.to_lowercase().contains(&trimmed.to_lowercase())
}

/// Evaluate all applicable enabled Release Profiles against a release title.
/// Returns a list of human-readable rejection reasons (empty = accepted).
pub fn evaluate_release_profiles(
    title: &str,
    indexer_id: Option<&str>,
    item_tags: &[String],
    profiles: &[ReleaseProfileRule],
) -> Vec<String> {
    let mut rejections = Vec::new();

    for profile in profiles {
        if !profile.enabled {
            continue;
        }
        if let Some(ref scoped_idx) = profile.indexer_id
            && indexer_id != Some(scoped_idx.as_str())
        {
            continue;
        }
        if !profile.tags.is_empty() {
            let tag_hit = profile.tags.iter().any(|pt| {
                item_tags
                    .iter()
                    .any(|it| it.eq_ignore_ascii_case(pt.trim()))
            });
            if !tag_hit {
                continue;
            }
        }

        let required: Vec<&str> = profile
            .required
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if !required.is_empty() && !required.iter().any(|term| term_matches(title, term)) {
            rejections.push(format!(
                "Release profile \"{}\" requires one of: {}",
                profile.name,
                required.join(", ")
            ));
        }

        for term in profile
            .ignored
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            if term_matches(title, term) {
                rejections.push(format!(
                    "Release profile \"{}\" ignores term: {}",
                    profile.name, term
                ));
            }
        }
    }

    rejections
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(
        name: &str,
        required: &[&str],
        ignored: &[&str],
        indexer_id: Option<&str>,
        tags: &[&str],
    ) -> ReleaseProfileRule {
        ReleaseProfileRule {
            id: format!("rp-{name}"),
            name: name.to_string(),
            enabled: true,
            required: required.iter().map(|s| s.to_string()).collect(),
            ignored: ignored.iter().map(|s| s.to_string()).collect(),
            indexer_id: indexer_id.map(str::to_string),
            tags: tags.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn required_and_ignored_plain_and_regex_terms() {
        let profiles = vec![
            rule("Anime Subs", &["SubsPlease", "/erai[-.]raws/i"], &["/\\bRAW\\b/"], None, &["anime"]),
            rule("No Hardsubs", &[], &["KORSUB", "HC"], None, &[]),
        ];

        // Matches required + no ignored
        let r1 = evaluate_release_profiles(
            "[Erai-raws] Frieren - 01 [1080p].mkv",
            Some("idx-1"),
            &["anime".to_string()],
            &profiles,
        );
        assert!(r1.is_empty(), "expected accept, got {r1:?}");

        // Fails required for anime-tagged item
        let r2 = evaluate_release_profiles(
            "[RandomGroup] Frieren - 01 [1080p].mkv",
            Some("idx-1"),
            &["anime".to_string()],
            &profiles,
        );
        assert_eq!(r2.len(), 1);
        assert!(r2[0].contains("requires one of"));

        // Non-anime item skips anime-tagged profile, but hits global ignored rule
        let r3 = evaluate_release_profiles(
            "Dune.Part.Two.2024.1080p.KORSUB.WEBRip",
            Some("idx-1"),
            &["movies".to_string()],
            &profiles,
        );
        assert_eq!(r3.len(), 1);
        assert!(r3[0].contains("KORSUB"));
    }

    #[test]
    fn indexer_scoped_and_disabled_profiles() {
        let mut disabled = rule("Disabled", &[], &["1080p"], None, &[]);
        disabled.enabled = false;
        let profiles = vec![
            disabled,
            rule("Nyaa Only", &[], &["HEVC"], Some("idx-nyaa"), &[]),
        ];

        // Different indexer is unaffected
        assert!(
            evaluate_release_profiles("Show.S01E01.1080p.HEVC", Some("idx-other"), &[], &profiles)
                .is_empty()
        );
        // Scoped indexer rejects HEVC
        let rej =
            evaluate_release_profiles("Show.S01E01.1080p.HEVC", Some("idx-nyaa"), &[], &profiles);
        assert_eq!(rej.len(), 1);
        assert!(rej[0].contains("Nyaa Only"));
    }
}
