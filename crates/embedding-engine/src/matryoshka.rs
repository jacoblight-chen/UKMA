//! Matryoshka dimensional truncation (§25.2, FMA §10.3).
//!
//! A Matryoshka-trained embedding carries its semantics in the leading
//! dimensions, so a prefix of the vector is a usable (lower-precision)
//! embedding without re-encoding. This module provides the prefix cut plus
//! the L2 renormalisation that keeps cosine geometry intact across
//! dimensions; the quality gate for a truncated dimension is a *deployment*
//! fact, reported honestly via
//! [`memory_domain::language::truncation_status`] rather than guessed here.

use crate::EmbeddingError;

/// The registered Matryoshka dimensions for the 1024-dimension reference
/// space (FMA §10.3: SM 1024d / EM 512d / WM 256d).
pub const MATRYOSHKA_DIMENSIONS: [usize; 3] = [256, 512, 1024];

/// Whether `dimension` is a registered Matryoshka dimension.
pub fn is_registered(dimension: usize) -> bool {
    MATRYOSHKA_DIMENSIONS.contains(&dimension)
}

/// Take the leading `dimension` components and renormalise to unit L2 norm.
///
/// Errors: [`EmbeddingError::InvalidArgument`] when the dimension is not
/// registered, when the vector is shorter than it (truncating past the source
/// vector would fabricate components), when a prefix component is not finite,
/// or when the prefix norm is zero — a zero vector has no direction and
/// renormalisation would divide by zero, so the honest answer is a refusal,
/// never a silent all-zeros vector.
pub fn truncate(vector: &[f32], dimension: usize) -> Result<Vec<f32>, EmbeddingError> {
    if !is_registered(dimension) {
        return Err(EmbeddingError::InvalidArgument {
            field: "dimension",
            reason: format!(
                "{dimension} is not a registered Matryoshka dimension; \
                 registered: {:?}",
                MATRYOSHKA_DIMENSIONS
            ),
        });
    }
    if vector.len() < dimension {
        return Err(EmbeddingError::InvalidArgument {
            field: "vector",
            reason: format!(
                "vector of length {} is shorter than the requested \
                 dimension {dimension}; truncation would fabricate components",
                vector.len()
            ),
        });
    }
    let prefix = &vector[..dimension];
    for (index, value) in prefix.iter().enumerate() {
        if !value.is_finite() {
            return Err(EmbeddingError::InvalidArgument {
                field: "vector",
                reason: format!("vector[{index}] is not finite"),
            });
        }
    }
    let norm: f64 = prefix
        .iter()
        .map(|value| f64::from(*value) * f64::from(*value))
        .sum::<f64>()
        .sqrt();
    if norm <= f64::EPSILON {
        return Err(EmbeddingError::InvalidArgument {
            field: "vector",
            reason: "the truncated prefix has zero norm; a zero vector has no direction \
                     and is never silently returned as an embedding"
                .to_string(),
        });
    }
    Ok(prefix
        .iter()
        .map(|value| (f64::from(*value) / norm) as f32)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registered_dimensions_are_the_fma_trio() {
        assert!(is_registered(256));
        assert!(is_registered(512));
        assert!(is_registered(1024));
        assert!(!is_registered(384));
        assert!(!is_registered(0));
        assert!(!is_registered(2048));
    }

    #[test]
    fn truncation_keeps_the_prefix_and_renormalises_to_unit_norm() {
        let source: Vec<f32> = (0..1024)
            .map(|index| (index as f32 + 1.0) / 1024.0)
            .collect();
        let truncated = truncate(&source, 512).unwrap();
        assert_eq!(truncated.len(), 512);
        // The prefix is preserved component-wise (before renormalisation).
        for (index, value) in truncated.iter().enumerate().take(512) {
            assert!(*value > 0.0);
            assert!(value <= &source[index]);
        }
        let norm: f64 = truncated
            .iter()
            .map(|value| f64::from(*value) * f64::from(*value))
            .sum::<f64>()
            .sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "norm = {norm}");
    }

    #[test]
    fn a_full_dimension_truncation_is_the_identity_for_a_unit_vector() {
        let unit: Vec<f32> = {
            let mut vector = vec![0.0f32; 1024];
            vector[7] = 1.0;
            vector
        };
        let truncated = truncate(&unit, 1024).unwrap();
        assert_eq!(truncated[7], 1.0);
        assert_eq!(truncated[0], 0.0);
    }

    #[test]
    fn invalid_inputs_are_refused_not_padded_or_coerced() {
        let short = vec![0.5f32; 300];
        // Not a registered dimension.
        assert!(matches!(
            truncate(&short, 384),
            Err(EmbeddingError::InvalidArgument { .. })
        ));
        // Registered but longer than the source vector.
        assert!(matches!(
            truncate(&short, 512),
            Err(EmbeddingError::InvalidArgument { .. })
        ));
        // A non-finite component inside the prefix.
        let mut broken = vec![0.5f32; 256];
        broken[3] = f64::NAN as f32;
        let error = truncate(&broken, 256).unwrap_err();
        assert_eq!(error.code(), "INVALID_ARGUMENT");
        // A zero prefix is refused, never returned as an embedding.
        let zero = vec![0.0f32; 256];
        assert!(matches!(
            truncate(&zero, 256),
            Err(EmbeddingError::InvalidArgument { .. })
        ));
    }
}
