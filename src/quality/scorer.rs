use regex::RegexBuilder;
use serde::Serialize;

use crate::library::parser::{ParsedRelease, parse_release_name};

use super::{CustomFormat, FormatCondition, QualityProfile, resolve_quality_name};

#[derive(Debug, Clone, Serialize)]
pub struct MatchedFormat {
    pub id: String,
    pub name: String,
    pub score: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReleaseEvaluation {
    pub raw_title: String,
    pub parsed: ParsedRelease,
    pub quality: String,
    /// Lower index in profile.qualities = higher rank (0 is highest).
    pub quality_rank: Option<usize>,
    pub quality_allowed: bool,
    pub matched_formats: Vec<MatchedFormat>,
    pub custom_format_score: i32,
    pub accepted: bool,
    pub rejection_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpgradeDecision {
    pub should_upgrade: bool,
    pub reason: String,
}

/// Evaluate a release name (plus optional size & runtime) against a QualityProfile and CustomFormats.
pub fn score_release(
    raw_title: &str,
    size_bytes: Option<u64>,
    runtime_mins: Option<i32>,
    profile: &QualityProfile,
    formats: &[CustomFormat],
) -> ReleaseEvaluation {
    let parsed = parse_release_name(raw_title);
    let quality = resolve_quality_name(&parsed);

    let mut rejection_reasons = Vec::new();

    // 1. Check quality tier allow-list and rank
    let tier_pos = profile
        .qualities
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(&quality));

    let (quality_allowed, quality_rank) = match tier_pos {
        Some(idx) => {
            let tier = &profile.qualities[idx];
            if !tier.allowed {
                rejection_reasons.push(format!(
                    "Quality '{quality}' is not allowed in profile '{}'",
                    profile.name
                ));
            }
            // Optional MB/min size limit check
            if let (Some(bytes), Some(mins)) = (size_bytes, runtime_mins)
                && mins > 0
            {
                let mb_per_min = (bytes as f64 / (1024.0 * 1024.0)) / (mins as f64);
                if let Some(min_mb) = tier.min_mb_per_min
                    && mb_per_min < min_mb
                {
                    rejection_reasons.push(format!(
                        "Size {mb_per_min:.1} MB/min is below minimum {min_mb:.1} MB/min for {quality}"
                    ));
                }
                if let Some(max_mb) = tier.max_mb_per_min
                    && max_mb > 0.0
                    && mb_per_min > max_mb
                {
                    rejection_reasons.push(format!(
                        "Size {mb_per_min:.1} MB/min exceeds maximum {max_mb:.1} MB/min for {quality}"
                    ));
                }
            }
            (tier.allowed, Some(idx))
        }
        None => {
            rejection_reasons.push(format!(
                "Quality '{quality}' is not defined in profile '{}'",
                profile.name
            ));
            (false, None)
        }
    };

    // 2. Evaluate Custom Formats
    let mut matched_formats = Vec::new();
    let mut custom_format_score = 0;

    for cf in formats {
        if matches_custom_format(raw_title, &parsed, cf) {
            let score = profile.format_scores.get(&cf.id).copied().unwrap_or(0);
            custom_format_score += score;
            matched_formats.push(MatchedFormat {
                id: cf.id.clone(),
                name: cf.name.clone(),
                score,
            });
        }
    }

    if custom_format_score < profile.min_format_score {
        rejection_reasons.push(format!(
            "Custom format score ({custom_format_score}) is below minimum ({})",
            profile.min_format_score
        ));
    }

    let accepted = rejection_reasons.is_empty();

    ReleaseEvaluation {
        raw_title: raw_title.to_string(),
        parsed,
        quality,
        quality_rank,
        quality_allowed,
        matched_formats,
        custom_format_score,
        accepted,
        rejection_reasons,
    }
}

/// Decide whether `candidate` should upgrade `current` under `profile`.
pub fn is_upgrade(
    current: &ReleaseEvaluation,
    candidate: &ReleaseEvaluation,
    profile: &QualityProfile,
) -> UpgradeDecision {
    if !candidate.accepted {
        return UpgradeDecision {
            should_upgrade: false,
            reason: format!("Candidate rejected: {}", candidate.rejection_reasons.join("; ")),
        };
    }

    if !profile.upgrade_allowed {
        return UpgradeDecision {
            should_upgrade: false,
            reason: "Upgrades are disabled for this quality profile".to_string(),
        };
    }

    let cutoff_rank = profile
        .qualities
        .iter()
        .position(|q| q.name.eq_ignore_ascii_case(&profile.cutoff_quality));

    let cur_rank = current.quality_rank.unwrap_or(usize::MAX);
    let cand_rank = candidate.quality_rank.unwrap_or(usize::MAX);

    // Lower rank index = higher quality.
    let current_meets_quality_cutoff = cutoff_rank.is_some_and(|c| cur_rank <= c);

    // 1. Candidate has strictly higher quality tier
    if cand_rank < cur_rank {
        if current_meets_quality_cutoff {
            return UpgradeDecision {
                should_upgrade: false,
                reason: format!(
                    "Current quality '{}' already meets cutoff '{}'",
                    current.quality, profile.cutoff_quality
                ),
            };
        }
        return UpgradeDecision {
            should_upgrade: true,
            reason: format!(
                "Higher quality tier: '{}' -> '{}'",
                current.quality, candidate.quality
            ),
        };
    }

    // 2. Same quality tier -> compare Custom Format scores
    if cand_rank == cur_rank {
        if current.custom_format_score >= profile.cutoff_format_score {
            return UpgradeDecision {
                should_upgrade: false,
                reason: format!(
                    "Current CF score ({}) already meets cutoff ({})",
                    current.custom_format_score, profile.cutoff_format_score
                ),
            };
        }

        let min_inc = profile.min_upgrade_increment.max(1);
        let delta = candidate.custom_format_score - current.custom_format_score;
        if delta >= min_inc {
            return UpgradeDecision {
                should_upgrade: true,
                reason: format!(
                    "Higher CF score (+{delta}): {} -> {}",
                    current.custom_format_score, candidate.custom_format_score
                ),
            };
        }
        return UpgradeDecision {
            should_upgrade: false,
            reason: format!(
                "CF score delta ({delta}) is below minimum upgrade increment ({min_inc})"
            ),
        };
    }

    UpgradeDecision {
        should_upgrade: false,
        reason: format!(
            "Candidate quality '{}' is lower than current '{}'",
            candidate.quality, current.quality
        ),
    }
}

/// Evaluate all conditions of a Custom Format:
/// - All `required == true` conditions MUST pass.
/// - If any `required == false` (optional) conditions exist, at least ONE of them MUST pass.
pub fn matches_custom_format(raw_title: &str, parsed: &ParsedRelease, cf: &CustomFormat) -> bool {
    if cf.conditions.is_empty() {
        return false;
    }

    let mut has_optional = false;
    let mut any_optional_passed = false;

    for cond in &cf.conditions {
        let passed = evaluate_condition(raw_title, parsed, cond);
        if cond.required {
            if !passed {
                return false;
            }
        } else {
            has_optional = true;
            if passed {
                any_optional_passed = true;
            }
        }
    }

    !has_optional || any_optional_passed
}

fn evaluate_condition(raw_title: &str, parsed: &ParsedRelease, cond: &FormatCondition) -> bool {
    let cond_type = cond.condition_type.to_ascii_lowercase();
    let is_source = matches!(
        cond_type.as_str(),
        "source" | "sourcespecification" | "quality_modifier" | "qualitymodifierspecification"
    );
    let joined_langs;
    let target = match cond_type.as_str() {
        "release_title" | "releasetitlespecification" => Some(raw_title),
        "release_group" | "releasegroupspecification" => parsed.release_group.as_deref(),
        "resolution" | "resolutionspecification" => parsed.resolution.as_deref(),
        "source" | "sourcespecification" | "quality_modifier" | "qualitymodifierspecification" => {
            parsed.quality_source.as_deref().or(Some(raw_title))
        }
        "hdr" | "hdr_format" => parsed.hdr_format.as_deref(),
        "audio_codec" => parsed.audio_codec.as_deref(),
        "video_codec" => parsed.video_codec.as_deref(),
        "edition" | "editionspecification" => parsed.edition.as_deref(),
        "language" | "languagespecification" => {
            if parsed.languages.is_empty() {
                None
            } else {
                joined_langs = parsed.languages.join(" ");
                Some(joined_langs.as_str())
            }
        }
        _ => Some(raw_title),
    };

    let matches_text = |text: &str| -> bool {
        RegexBuilder::new(&cond.pattern)
            .case_insensitive(true)
            .build()
            .map(|re| re.is_match(text))
            .unwrap_or_else(|_| {
                text.to_ascii_lowercase()
                    .contains(&cond.pattern.to_ascii_lowercase())
            })
    };

    let matched = match target {
        Some(text) => {
            let direct = matches_text(text);
            if !direct && is_source && text.contains('-') {
                // Allow patterns like "WEBDL" (from TRaSH guides) to match normalized "WEB-DL".
                matches_text(&text.replace('-', ""))
            } else {
                direct
            }
        }
        None => false,
    };

    if cond.negate { !matched } else { matched }
}
