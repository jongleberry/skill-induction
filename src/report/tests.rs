use super::*;
use crate::model::Location;

#[test]
fn examples_reserve_space_for_an_additional_harness_and_cap_locations() {
    let mut evidence = Evidence::default();
    for line in [1, 1, 2, 3, 4] {
        evidence.add(&Location::Line { line }, 1, 0);
    }
    assert_eq!(
        evidence.examples,
        [
            Location::Line { line: 1 },
            Location::Line { line: 2 },
            Location::Line { line: 3 }
        ]
    );
    let mut group = Aggregate::default();
    for source in ["a", "b", "c", "d"] {
        group.add(&evidence, Path::new(source), source, Harness::Claude);
    }
    assert_eq!(
        group
            .examples
            .iter()
            .map(|e| e.source.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    group.add(&evidence, Path::new("e"), "e", Harness::Grok);
    assert_eq!(
        group
            .examples
            .iter()
            .map(|e| e.source.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "e"]
    );
}

#[test]
fn preserves_counts_when_existing_summary_has_no_location() {
    let mut group = Aggregate::default();
    let evidence = Evidence {
        occurrences: 3,
        attempts: 5,
        uncached_input_tokens: 0,
        examples: vec![],
        ..Evidence::default()
    };
    assert!(
        group
            .add(&evidence, Path::new("source"), "session", Harness::Claude)
            .is_none()
    );
    assert_eq!((group.occurrences, group.attempts), (3, 5));
    assert!(group.examples.is_empty());
}

#[test]
fn impact_keeps_the_lower_session_median_and_explicit_timing_coverage() {
    let mut recovery = Recovery::default();
    for attempts in [1, 3, 7, 100] {
        recovery.add(&Evidence {
            attempts,
            timed_calls: 1,
            observed_ms: 200,
            ..Evidence::default()
        });
    }
    let impact = recovery.impact(4);
    assert_eq!(impact.median_attempts, 3);
    assert_eq!(impact.timed_calls, 4);
    assert_eq!(impact.observed_ms, 800);
}

#[test]
fn aggregate_retains_model_counts_even_when_a_summary_has_no_example() {
    let mut group = Aggregate::default();
    let evidence = Evidence {
        occurrences: 2,
        models: BTreeMap::from([("model-a".into(), 1)]),
        repositories: BTreeMap::from([("github.com/example/repo".into(), 1)]),
        ..Evidence::default()
    };
    group.add(&evidence, Path::new("source"), "session", Harness::Codex);
    assert_eq!(
        group.models_by_harness[&Harness::Codex].models["model-a"],
        1
    );
    assert_eq!(
        group.models_by_harness[&Harness::Codex].unknown_occurrences,
        1
    );
    assert_eq!(group.repository_unknown_occurrences, 1);
}
