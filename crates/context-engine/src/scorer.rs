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

/// The domain a quality measurement rests on (FC-C1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityDomain {
    /// A synthetic or training corpus. Certifies that the training pipeline
    /// runs and is reproducible — **never** the model's retrieval quality.
    Training,
    /// Real product traffic (session flow the product actually sees). The
    /// only domain whose numbers may promote a trained model.
    Product,
}

/// Minimum labeled samples for a product-domain report to qualify (FC-C1).
///
/// Below this count a "win" is noise, not evidence; the number is a floor
/// for honesty, not a target to tune toward.
pub const PRODUCT_DOMAIN_MIN_SAMPLES: usize = 200;

/// One quality measurement presented to [`promotion_decision`] (FC-C1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualityReport {
    /// Which corpus the numbers were measured on.
    pub domain: QualityDomain,
    /// How many labeled samples the measurement rests on.
    pub sample_count: usize,
    /// The baseline's quality on that domain (e.g. recall@k or NDCG).
    pub baseline_quality: f64,
    /// The trained model's quality on the same domain and metric.
    pub model_quality: f64,
}

/// One labeled sample of the measured domain (FC-C1): a complete
/// §22.2 feature vector plus the ground-truth "was referenced later" fact —
/// the plan's designated label source (product mechanics, never a text
/// overlap proxy).
#[derive(Debug, Clone, PartialEq)]
pub struct QualitySample {
    /// The complete feature vector, in the fixed order of [`Feature::ALL`].
    pub vector: FeatureVector,
    /// Whether the item was referenced later (the ground truth).
    pub referenced: bool,
}

/// Measure baseline-vs-model recall@k over a labeled sample set and return
/// the [`QualityReport`] a [`promotion_decision`] consumes (FC-C1).
///
/// The two scorers are closures so this crate keeps no dependency on the
/// model runtime: the caller wires `BaselineScorer::score` for the baseline
/// and the provisioned model's scorer (e.g. `MlpScorer`) for the model.
///
/// Metric: **recall@k of the referenced items** — after scoring the whole
/// set, the share of `referenced` items that land in the top `k`. It
/// answers the product question directly: "when the fold keeps only the top
/// k, does the trained model keep the items that were actually needed?"
///
/// Refusals (never coerced): an empty sample set, `k == 0`, any incomplete
/// sample (§22.2 — a missing value is never zero-filled), a scorer returning
/// `None` on a complete vector, or a non-finite score. The `domain` is the
/// caller's *declaration* of where the samples came from; the gate reads it
/// and refuses anything but the product domain — this function measures
/// honestly, [`promotion_decision`] decides honestly.
pub fn measure_quality(
    samples: &[QualitySample],
    domain: QualityDomain,
    k: usize,
    baseline: &dyn Fn(&FeatureVector) -> Option<f64>,
    model: &dyn Fn(&FeatureVector) -> Option<f64>,
) -> Result<QualityReport, String> {
    if samples.is_empty() {
        return Err("an empty sample set measures nothing".to_string());
    }
    if k == 0 {
        return Err("k must be >= 1; recall@0 is undefined".to_string());
    }
    let mut rows: Vec<(f64, f64, bool)> = Vec::with_capacity(samples.len());
    for sample in samples {
        if !sample.vector.is_complete() {
            return Err(
                "an incomplete feature vector is refused, never zero-filled (§22.2)".to_string(),
            );
        }
        let base = baseline(&sample.vector).ok_or_else(|| {
            "the baseline scorer refused a complete vector; the measurement cannot run".to_string()
        })?;
        let trained = model(&sample.vector).ok_or_else(|| {
            "the model scorer refused a complete vector; the measurement cannot run".to_string()
        })?;
        if !base.is_finite() || !trained.is_finite() {
            return Err("a non-finite score is refused, not compared".to_string());
        }
        rows.push((base, trained, sample.referenced));
    }
    let recall = |index: usize| -> f64 {
        let positives = rows.iter().filter(|row| row.2).count();
        if positives == 0 {
            return 0.0;
        }
        let score_of = |row: &(f64, f64, bool)| -> f64 {
            // 0 = baseline, 1 = model; the label never participates in the
            // ranking.
            if index == 0 {
                row.0
            } else {
                row.1
            }
        };
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by(|a, b| {
            score_of(&rows[*b])
                .partial_cmp(&score_of(&rows[*a]))
                .map(|ord| ord.then_with(|| a.cmp(b)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let top: std::collections::BTreeSet<usize> = order.into_iter().take(k).collect();
        let kept = rows
            .iter()
            .enumerate()
            .filter(|(index, row)| row.2 && top.contains(index))
            .count();
        kept as f64 / positives as f64
    };
    Ok(QualityReport {
        domain,
        sample_count: samples.len(),
        baseline_quality: recall(0),
        model_quality: recall(1),
    })
}

/// Whether a trained scorer may replace [`BaselineScorer`] (FC-C1).
///
/// `Ok(())` promotes; `Err(reason)` refuses with the named reason. The
/// refusal is the honest default: an unqualified, under-sampled or
/// training-domain "win" keeps the baseline in place rather than swapping a
/// measured model for an unmeasured one.
pub fn promotion_decision(report: &QualityReport) -> Result<(), String> {
    if report.domain != QualityDomain::Product {
        return Err(
            "training-domain metrics certify the pipeline, not retrieval quality; \
             measure on the product domain before promoting (FC-C1)"
                .to_string(),
        );
    }
    if report.sample_count < PRODUCT_DOMAIN_MIN_SAMPLES {
        return Err(format!(
            "product-domain measurement rests on {} samples; at least \
             {PRODUCT_DOMAIN_MIN_SAMPLES} are required to qualify",
            report.sample_count
        ));
    }
    if !report.baseline_quality.is_finite() || !report.model_quality.is_finite() {
        return Err("non-finite quality numbers are refused, not compared".to_string());
    }
    if report.model_quality <= report.baseline_quality {
        return Err(format!(
            "the trained model ({:.4}) did not beat the baseline ({:.4}) on the product \
             domain; the baseline stays",
            report.model_quality, report.baseline_quality
        ));
    }
    Ok(())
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

    // ---- FC-C1: product-domain promotion gate ----

    /// Positive: a product-domain measurement that beats the baseline on
    /// enough samples promotes the trained model.
    #[test]
    fn a_product_domain_win_promotes_the_trained_model() {
        let report = QualityReport {
            domain: QualityDomain::Product,
            sample_count: PRODUCT_DOMAIN_MIN_SAMPLES,
            baseline_quality: 0.61,
            model_quality: 0.68,
        };
        assert!(promotion_decision(&report).is_ok());
    }

    /// Negative: training-domain metrics certify the pipeline, never the
    /// model — a perfect training-domain number still refuses (the FC-C1
    /// label-leak lesson: held-out AUC ≈ 1.0 on the synthetic corpus is an
    /// artefact, and the gain lived in the sample set's own domain).
    #[test]
    fn a_perfect_training_domain_number_still_refuses() {
        let report = QualityReport {
            domain: QualityDomain::Training,
            sample_count: 100_000,
            baseline_quality: 0.1,
            model_quality: 1.0,
        };
        let refusal = promotion_decision(&report).unwrap_err();
        assert!(
            refusal.contains("training"),
            "the refusal must name the domain: {refusal}"
        );
    }

    /// Boundary: a product-domain win below the minimum sample count is
    /// still a refusal — an unqualified win is not evidence.
    #[test]
    fn a_product_domain_win_below_the_minimum_samples_refuses() {
        let report = QualityReport {
            domain: QualityDomain::Product,
            sample_count: PRODUCT_DOMAIN_MIN_SAMPLES - 1,
            baseline_quality: 0.5,
            model_quality: 0.9,
        };
        assert!(promotion_decision(&report).is_err());
    }

    // ---- FC-C1: the measurement harness ----

    /// A complete sample whose `query_cosine` drives the score through the
    /// closure (labels independent of what each scorer reads is the caller's
    /// duty; the harness measures, it does not label).
    fn sample(cosine: f64, referenced: bool) -> QualitySample {
        let mut vector = FeatureVector::new();
        for feature in Feature::ALL {
            vector = vector.with(feature, 0.0);
        }
        QualitySample {
            vector: vector.with(Feature::QueryCosine, cosine),
            referenced,
        }
    }

    /// Positive: recall@k of referenced items, measured for both scorers.
    #[test]
    fn measure_quality_computes_recall_at_k_for_both_scorers() {
        // Four positives (cosine >= 0.8), four negatives. A model scorer
        // that ranks purely by cosine recovers all positives; the baseline
        // closure ranks by a weaker signal and misses some.
        let samples = vec![
            sample(0.9, true),
            sample(0.8, true),
            sample(0.75, true),
            sample(0.85, true),
            sample(0.2, false),
            sample(0.3, false),
            sample(0.1, false),
            sample(0.25, false),
        ];
        let report = measure_quality(
            &samples,
            QualityDomain::Product,
            4,
            &|vector: &FeatureVector| {
                // A weak baseline: inverted ranking (worst first).
                Some(-vector.get(Feature::QueryCosine).unwrap_or(0.0))
            },
            &|vector: &FeatureVector| Some(vector.get(Feature::QueryCosine).unwrap_or(0.0)),
        )
        .expect("measurement runs");
        assert_eq!(report.sample_count, 8);
        assert_eq!(report.model_quality, 1.0, "the model keeps all 4 positives");
        assert!(
            report.baseline_quality < 0.5,
            "the inverted baseline loses positives: {}",
            report.baseline_quality
        );
        // The gate still refuses: 8 samples are honest numbers but under
        // the qualification floor — a win is not evidence below it.
        let refusal = promotion_decision(&report).unwrap_err();
        assert!(
            refusal.contains("samples"),
            "the refusal names the floor: {refusal}"
        );
    }

    /// Failure paths: empty sets, k=0, incomplete samples and refusing
    /// scorers are all named refusals — never a fabricated number.
    #[test]
    fn measure_quality_refuses_unmeasurable_inputs() {
        let good = sample(0.5, true);
        let baseline =
            |vector: &FeatureVector| Some(vector.get(Feature::QueryCosine).unwrap_or(0.0));
        // Empty set.
        assert!(measure_quality(&[], QualityDomain::Product, 1, &baseline, &baseline).is_err());
        // k = 0.
        assert!(measure_quality(
            std::slice::from_ref(&good),
            QualityDomain::Product,
            0,
            &baseline,
            &baseline
        )
        .is_err());
        // An incomplete sample (§22.2).
        let mut partial = FeatureVector::new();
        for feature in Feature::ALL {
            if feature == Feature::QueryCosine {
                continue;
            }
            partial = partial.with(feature, 0.0);
        }
        let incomplete = QualitySample {
            vector: partial,
            referenced: true,
        };
        assert!(measure_quality(
            &[incomplete],
            QualityDomain::Product,
            1,
            &baseline,
            &baseline
        )
        .is_err());
        // A refusing scorer.
        let refuse = |_vector: &FeatureVector| None;
        assert!(measure_quality(
            std::slice::from_ref(&good),
            QualityDomain::Product,
            1,
            &baseline,
            &refuse
        )
        .is_err());
    }

    /// Boundary: a product-domain measurement that ends in a tie refuses —
    /// the harness number feeds the gate unchanged.
    #[test]
    fn a_tied_measurement_refuses_promotion() {
        let samples = vec![sample(0.9, true), sample(0.2, false)];
        let scorer = |vector: &FeatureVector| Some(vector.get(Feature::QueryCosine).unwrap_or(0.0));
        let report =
            measure_quality(&samples, QualityDomain::Product, 1, &scorer, &scorer).expect("runs");
        assert_eq!(report.model_quality, report.baseline_quality);
        assert!(promotion_decision(&report).is_err());
    }

    /// Failure paths: non-finite or non-winning numbers are refusals.
    #[test]
    fn non_finite_and_non_winning_reports_refuse() {
        let mut report = QualityReport {
            domain: QualityDomain::Product,
            sample_count: 1_000,
            baseline_quality: 0.6,
            model_quality: 0.7,
        };
        assert!(promotion_decision(&report).is_ok());
        // A tie is not a win.
        report.model_quality = report.baseline_quality;
        assert!(promotion_decision(&report).is_err());
        // A non-finite number is refused, not compared.
        report.model_quality = f64::NAN;
        assert!(promotion_decision(&report).is_err());
    }
}
