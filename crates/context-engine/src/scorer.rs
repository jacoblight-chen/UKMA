//! Baseline importance scorer for the §22.2 feature vector.
//!
//! This fills the `model_score` slot of [`crate::folding::decide`] with a
//! **heuristic baseline**, not a trained model: the weights below are
//! documented design choices, never learned evidence, and MUST NOT be cited
//! as `ML-003`/recalls numbers. A deployment that provisions a trained
//! 20K-parameter MLP supplies it through the same
//! `model_score: Option<f64>` channel; this baseline is what runs when no
//! model is wired, so folding degrades deterministically instead of
//! stalling (FO-002).
//!
//! Contract with the caller: feature values must be pre-normalised (rates and
//! bounded values in `[0,1]`; counts may be raw — the weights below expect
//! small counts). An incomplete or non-finite vector yields `None`, which
//! [`crate::folding::decide`] records as an honest fallback reason.

use crate::folding::{Feature, FeatureVector, FEATURE_COUNT};

/// Logistic squash into `(0,1)`.
fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

/// A deterministic weighted-linear importance scorer over the 22 canonical
/// features (§22.2), sigmoid-bounded.
#[derive(Debug, Clone, PartialEq)]
pub struct BaselineScorer {
    weights: [f64; FEATURE_COUNT],
    bias: f64,
}

impl Default for BaselineScorer {
    fn default() -> Self {
        let mut weights = [0.0f64; FEATURE_COUNT];
        // Semantic: what the content is about and how well it matches.
        weights[Feature::TfidfRarity.index()] = 0.3;
        weights[Feature::SemanticDensity.index()] = 0.5;
        weights[Feature::QueryCosine.index()] = 1.0;
        // Structural: signals that the block carries actionable content.
        weights[Feature::ToolCallCount.index()] = 0.2;
        weights[Feature::FilePathCount.index()] = 0.2;
        // Interaction: the strongest baseline signals.
        weights[Feature::PreviouslyReferenced.index()] = 1.2;
        weights[Feature::ReferenceCount.index()] = 0.3;
        weights[Feature::HasQuestion.index()] = 0.5;
        weights[Feature::HasInstructionKeyword.index()] = 1.5;
        weights[Feature::ErrorIndicator.index()] = 0.8;
        Self {
            weights,
            bias: -0.5,
        }
    }
}

impl BaselineScorer {
    /// A scorer with explicit weights (all `FEATURE_COUNT` entries, in the
    /// canonical order of [`Feature::ALL`]).
    pub fn new(weights: [f64; FEATURE_COUNT], bias: f64) -> Self {
        Self { weights, bias }
    }

    /// Score one feature vector.
    ///
    /// `None` when the vector is incomplete (a missing value MUST NOT be
    /// coerced to zero, §22.2) or when any present value is not finite.
    pub fn score(&self, vector: &FeatureVector) -> Option<f64> {
        if !vector.is_complete() {
            return None;
        }
        let mut activation = self.bias;
        for (index, weight) in self.weights.iter().enumerate() {
            let value = vector
                .get(Feature::ALL[index])
                .expect("complete vector carries every feature");
            if !value.is_finite() {
                return None;
            }
            activation += weight * value;
        }
        if !activation.is_finite() {
            return None;
        }
        Some(sigmoid(activation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A complete vector with neutral values.
    fn neutral() -> FeatureVector {
        let mut vector = FeatureVector::new();
        for feature in Feature::ALL {
            vector = vector.with(feature, 0.0);
        }
        vector
    }

    #[test]
    fn an_incomplete_vector_is_refused_not_coerced() {
        let vector = neutral();
        // Drop one feature by rebuilding without it.
        let mut partial = FeatureVector::new();
        for feature in Feature::ALL {
            if feature == Feature::QueryCosine {
                continue;
            }
            partial = partial.with(feature, 0.0);
        }
        let scorer = BaselineScorer::default();
        assert!(scorer.score(&partial).is_none());
        assert!(vector.is_complete());
        assert!(scorer.score(&vector).is_some());
    }

    #[test]
    fn a_non_finite_value_is_refused() {
        let vector = neutral().with(Feature::SemanticDensity, f64::NAN);
        assert!(BaselineScorer::default().score(&vector).is_none());
    }

    #[test]
    fn the_baseline_orders_instruction_content_above_noise() {
        let scorer = BaselineScorer::default();
        let noise = neutral();
        let actionable = neutral()
            .with(Feature::HasInstructionKeyword, 1.0)
            .with(Feature::PreviouslyReferenced, 1.0)
            .with(Feature::QueryCosine, 0.8);
        let noise_score = scorer.score(&noise).expect("complete");
        let actionable_score = scorer.score(&actionable).expect("complete");
        assert!(
            actionable_score > noise_score,
            "{actionable_score} > {noise_score}"
        );
        // Sigmoid-bounded.
        assert!(noise_score > 0.0 && noise_score < 1.0);
        assert!(actionable_score > 0.0 && actionable_score < 1.0);
    }

    #[test]
    fn explicit_weights_are_honoured_componentwise() {
        let mut weights = [0.0f64; FEATURE_COUNT];
        weights[Feature::TokenCount.index()] = 1.0;
        let scorer = BaselineScorer::new(weights, 0.0);
        let mut vector = neutral();
        vector = vector.with(Feature::TokenCount, 2.0);
        // sigmoid(2.0)
        let score = scorer.score(&vector).expect("complete");
        assert!((score - 1.0 / (1.0 + (-2.0f64).exp())).abs() < 1e-12);
    }

    #[test]
    fn the_weight_vector_matches_the_canonical_feature_count() {
        assert_eq!(FEATURE_COUNT, 22);
        let scorer = BaselineScorer::default();
        assert_eq!(scorer.weights.len(), Feature::ALL.len());
        // The default scorer keeps mem-safe clone/copy semantics.
        let clone = scorer.clone();
        assert_eq!(clone, scorer);
    }
}
