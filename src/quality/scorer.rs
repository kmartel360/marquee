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
    score_release_with_bad_groups(raw_title, size_bytes, runtime_mins, profile, formats, &[])
}

/// Evaluate a release name with an explicit list of community bad release groups (for Simple Lifecycle Mode).
pub fn score_release_with_bad_groups(
    raw_title: &str,
    size_bytes: Option<u64>,
    runtime_mins: Option<i32>,
    profile: &QualityProfile,
    formats: &[CustomFormat],
    community_bad_groups: &[String],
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

    // 2. Evaluate either Simple Lifecycle Mode rules OR full Custom Formats
    let mut matched_formats = Vec::new();
    let mut custom_format_score = 0;

    if let Some(simple_cfg) = profile.simple_config.as_ref().filter(|c| c.enabled) {
        let (s_score, s_matched, s_rejections) =
            super::simple::evaluate_simple_rules(raw_title, &parsed, simple_cfg, community_bad_groups);
        custom_format_score = s_score;
        matched_formats = s_matched;
        rejection_reasons.extend(s_rejections);
    } else {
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

/// Evaluate all conditions of a Custom Format using exact Radarr/Sonarr v3 semantics:
/// - All `required == true` conditions MUST pass.
/// - `required == false` (optional) conditions are grouped by specification type
///   (`condition_type`): within each type group, at least ONE condition must pass
///   (OR within a type, AND across different types).
pub fn matches_custom_format(raw_title: &str, parsed: &ParsedRelease, cf: &CustomFormat) -> bool {
    if cf.conditions.is_empty() {
        return false;
    }

    let mut optional_groups: std::collections::HashMap<String, bool> =
        std::collections::HashMap::new();

    for cond in &cf.conditions {
        let passed = evaluate_condition(raw_title, parsed, cond);
        if cond.required {
            if !passed {
                return false;
            }
        } else {
            let group_key = normalize_condition_group(&cond.condition_type);
            let entry = optional_groups.entry(group_key).or_insert(false);
            if passed {
                *entry = true;
            }
        }
    }

    optional_groups.values().all(|&passed| passed)
}

fn normalize_condition_group(cond_type: &str) -> String {
    match cond_type.to_ascii_lowercase().as_str() {
        "release_title" | "releasetitlespecification" => "release_title".to_string(),
        "release_group" | "releasegroupspecification" => "release_group".to_string(),
        "resolution" | "resolutionspecification" => "resolution".to_string(),
        "source" | "sourcespecification" => "source".to_string(),
        "quality_modifier" | "qualitymodifierspecification" => "quality_modifier".to_string(),
        "edition" | "editionspecification" => "edition".to_string(),
        "language" | "languagespecification" => "language".to_string(),
        other => other.to_string(),
    }
}

fn evaluate_condition(raw_title: &str, parsed: &ParsedRelease, cond: &FormatCondition) -> bool {
    let cond_type = cond.condition_type.to_ascii_lowercase();
    if matches!(cond_type.as_str(), "size" | "sizespecification" | "indexer_flag" | "indexerflagspecification") {
        // Size and indexer-flag specs are not release-title regexes; avoid false positives.
        return cond.negate;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quality::sync::map_arr_numeric_field;

    #[test]
    fn optional_conditions_are_ored_within_type_and_anded_across_types() {
        // Profilarr Tier 1 style: optional Resolution (1080p) + optional ReleaseGroup (DON | FraMeSToR).
        // A 1080p release from SPARKS must NOT match just because Resolution=1080p passed.
        let cf = CustomFormat {
            id: "cf-tier1".to_string(),
            name: "1080p Quality Tier 1".to_string(),
            description: None,
            category: "release_groups".to_string(),
            include_when_renaming: false,
            conditions: vec![
                FormatCondition {
                    name: "1080p".to_string(),
                    condition_type: "resolution".to_string(),
                    pattern: "1080p".to_string(),
                    negate: false,
                    required: false,
                },
                FormatCondition {
                    name: "DON".to_string(),
                    condition_type: "release_group".to_string(),
                    pattern: "^DON$".to_string(),
                    negate: false,
                    required: false,
                },
                FormatCondition {
                    name: "FraMeSToR".to_string(),
                    condition_type: "release_group".to_string(),
                    pattern: "^FraMeSToR$".to_string(),
                    negate: false,
                    required: false,
                },
            ],
            source: "profilarr".to_string(),
            external_id: None,
        };

        let sparks = parse_release_name("Dune.Part.Two.2024.1080p.BluRay.x264-SPARKS");
        assert!(!matches_custom_format(
            "Dune.Part.Two.2024.1080p.BluRay.x264-SPARKS",
            &sparks,
            &cf
        ));

        let don = parse_release_name("Dune.Part.Two.2024.1080p.BluRay.x264-DON");
        assert!(matches_custom_format(
            "Dune.Part.Two.2024.1080p.BluRay.x264-DON",
            &don,
            &cf
        ));
    }

    #[test]
    fn radarr_and_sonarr_source_enums_map_correctly() {
        // Radarr: 7=WEB-DL, 8=WEBRip, 9=BluRay
        assert_eq!(
            map_arr_numeric_field("SourceSpecification", &serde_json::Number::from(7), false)
                .as_deref(),
            Some("WEB-?DL")
        );
        assert_eq!(
            map_arr_numeric_field("SourceSpecification", &serde_json::Number::from(8), false)
                .as_deref(),
            Some("WEBRip")
        );
        assert_eq!(
            map_arr_numeric_field("SourceSpecification", &serde_json::Number::from(9), false)
                .as_deref(),
            Some("BluRay")
        );

        // Sonarr: 3=WEB-DL, 4=WEBRip, 6=BluRay, 7=REMUX
        assert_eq!(
            map_arr_numeric_field("SourceSpecification", &serde_json::Number::from(3), true)
                .as_deref(),
            Some("WEB-?DL")
        );
        assert_eq!(
            map_arr_numeric_field("SourceSpecification", &serde_json::Number::from(4), true)
                .as_deref(),
            Some("WEBRip")
        );
        assert_eq!(
            map_arr_numeric_field("SourceSpecification", &serde_json::Number::from(6), true)
                .as_deref(),
            Some("BluRay")
        );
    }

    #[test]
    fn simple_lifecycle_mode_cam_codec_and_bad_groups() {
        let mut qualities = crate::quality::default_all_tiers(false);
        for q in &mut qualities {
            if matches!(q.name.as_str(), "CAM" | "WEBDL-1080p" | "Bluray-1080p") {
                q.allowed = true;
            }
        }
        let cfg = crate::quality::simple::SimpleProfileConfig {
            enabled: true,
            codec: "h264_only".to_string(),
            avoid_groups: vec!["1XBET".to_string()],
            prefer_groups: vec!["YTS".to_string()],
            ..Default::default()
        };

        let profile = QualityProfile {
            id: "simple-test".to_string(),
            name: "Watch ASAP".to_string(),
            media_type: "movie".to_string(),
            upgrade_allowed: true,
            cutoff_quality: "Bluray-1080p".to_string(),
            min_format_score: 0,
            cutoff_format_score: 0,
            min_upgrade_increment: 1,
            qualities,
            format_scores: std::collections::BTreeMap::new(),
            source: "custom".to_string(),
            external_id: None,
            simple_config: Some(cfg),
        };

        let bad_groups = vec!["YTS".to_string(), "MeGusta".to_string(), "EVO".to_string()];

        // 1. CAM / Workprint tier is allowed even from community LQ groups (EVO),
        //    while explicit user avoid_groups (1XBET) still blocks it.
        let cam = score_release_with_bad_groups(
            "Dune.Part.Two.2024.WORKPRINT.x264-EVO",
            None,
            None,
            &profile,
            &[],
            &bad_groups,
        );
        assert_eq!(cam.quality, "CAM");
        assert!(cam.accepted);

        let cam_explicit_avoid = score_release_with_bad_groups(
            "Dune.Part.Two.2024.HDCAM.x264-1XBET",
            None,
            None,
            &profile,
            &[],
            &bad_groups,
        );
        assert_eq!(cam_explicit_avoid.quality, "CAM");
        assert!(!cam_explicit_avoid.accepted);

        let ts = score_release_with_bad_groups(
            "Dune.Part.Two.2024.DVDSCR.x264-COLLECTiVE",
            None,
            None,
            &profile,
            &[],
            &bad_groups,
        );
        assert_eq!(ts.quality, "Telesync");
        assert!(!ts.accepted);

        // BR-DISK / raw disc images are blocked when block_junk is on
        let brdisk = score_release_with_bad_groups(
            "Dune.Part.Two.2024.1080p.BluRay.BDMV.x264-FOO",
            None,
            None,
            &profile,
            &[],
            &bad_groups,
        );
        assert!(!brdisk.accepted);

        // 2. H.265 blocked under h264_only
        let hevc = score_release_with_bad_groups(
            "Dune.Part.Two.2024.1080p.WEB-DL.x265-NTb",
            None,
            None,
            &profile,
            &[],
            &bad_groups,
        );
        assert!(!hevc.accepted);

        // 3. Community bad group MeGusta is blocked
        let bad = score_release_with_bad_groups(
            "Dune.Part.Two.2024.1080p.WEB-DL.x264-MeGusta",
            None,
            None,
            &profile,
            &[],
            &bad_groups,
        );
        assert!(!bad.accepted);

        // 4. Favorite group YTS overrides community bad group block
        let favorite = score_release_with_bad_groups(
            "Dune.Part.Two.2024.1080p.WEB-DL.x264-YTS",
            None,
            None,
            &profile,
            &[],
            &bad_groups,
        );
        assert!(favorite.accepted);
        assert!(favorite.custom_format_score > 0);
    }
}
