//! Cuantización Int8 de activaciones/pesos (Fase 1).
//!
//! Reglas del §11.4 (R-3, S-34): escala FIJA declarada por el modelo (nunca
//! derivada del máximo del tensor, que acoplaría filas y rompería la igualdad
//! bit a bit entre el camino por lotes y el secuencial), redondeo half-away-
//! from-zero determinista, saturación a ±127, y `mul_add` PROHIBIDO fuera de
//! las funciones compartidas entre caminos (aquí no se usa ninguno).

use crate::error::CoreError;

/// Tensor Int8 con escala declarada.
#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    /// Datos cuantizados (columna principal de la fila).
    pub data: Vec<i8>,
    /// Dimensión externa (filas).
    pub dim0: usize,
    /// Dimensión media.
    pub dim1: usize,
    /// Dimensión interna.
    pub dim2: usize,
    /// Escala fija declarada (S-34).
    pub scale: f32,
}

impl Tensor {
    /// Cuantiza `len` valores con la escala FIJA dada.
    ///
    /// # Errors
    /// Devuelve [`CoreError::Quantization`] si `scale ≤ 0` o `len > values.len()`.
    pub fn quantize_with_scale(
        dim0: usize,
        dim1: usize,
        dim2: usize,
        values: &[f32],
        len: usize,
        scale: f32,
    ) -> Result<Self, CoreError> {
        if scale <= 0.0 || !scale.is_finite() {
            return Err(CoreError::Quantization("escala debe ser > 0 y finita"));
        }
        if len > values.len() {
            return Err(CoreError::Quantization("len excede la entrada"));
        }
        let mut data = Vec::with_capacity(len);
        for v in &values[..len] {
            data.push(quantize_one(*v, scale));
        }
        Ok(Self {
            data,
            dim0,
            dim1,
            dim2,
            scale,
        })
    }

    /// Dequantiza: `q · scale` en f32 exacto (sin `mul_add`).
    #[must_use]
    pub fn dequantize(&self) -> Vec<f32> {
        self.data
            .iter()
            .map(|q| f32::from(*q) * self.scale)
            .collect()
    }

    /// Total de elementos presentes en el buffer cuantizado.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.data.len()
    }

    /// Vacío.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// Cuantización de un valor: `clamp(round(v/scale), -127, 127)`.
/// `f32::round` redondea half-away-from-zero: determinista por plataforma.
#[must_use]
pub fn quantize_one(v: f32, scale: f32) -> i8 {
    if !v.is_finite() || !scale.is_finite() || scale <= 0.0 {
        return if v.is_infinite() {
            if v.is_sign_negative() {
                -127
            } else {
                127
            }
        } else {
            0
        };
    }
    let q = (v / scale).round();
    if q.is_nan() {
        0
    } else if q >= 127.0 {
        127
    } else if q <= -127.0 {
        -127
    } else {
        // rama alcanzada solo con -127 < q < 127 y q integral (round()): el
        // cast no trunca valor real; pedantic no puede verlo (R-16: justificado)
        #[allow(clippy::cast_possible_truncation)]
        {
            q as i8
        }
    }
}

/// Argmax ESTABLE fallable: devuelve `None` si el slice está vacío o todos
/// los valores son `NaN`/`-Inf` (evita emitir el token `0` tras fallo FFI).
#[must_use]
pub fn try_stable_argmax(values: &[f32]) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut best_val = f32::NEG_INFINITY;
    for (i, v) in values.iter().enumerate() {
        if *v > best_val {
            best_val = *v;
            best = Some(i);
        }
    }
    best
}

/// Argmax ESTABLE: primer índice del máximo (empates → menor índice).
#[must_use]
pub fn stable_argmax(values: &[f32]) -> usize {
    try_stable_argmax(values).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    // REGLA S-34/R-3: sin mul_add (determinismo IEEE bit a bit) y comparación
    // EXACTA en las cotas de cuantización: los lints pedantic van en contra
    // de las reglas del spec — justificado (R-16)
    #![allow(clippy::suboptimal_flops, clippy::float_cmp)]

    use super::*;

    fn prop_config() -> proptest::prelude::ProptestConfig {
        proptest::prelude::ProptestConfig {
            cases: if cfg!(miri) { 16 } else { 1000 },
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x5EED_2026_1207),
            ..proptest::prelude::ProptestConfig::default()
        }
    }

    proptest::proptest! {
        #![proptest_config(prop_config())]

        /// Roundtrip con escala fija: error ≤ escala/2 dentro del rango
        /// representable (sin saturación).
        #[test]
        fn prop_roundtrip(values in proptest::collection::vec(-1.0f32..1.0f32, 1..16)) {
            let scale = 0.01_f32;
            let t = Tensor::quantize_with_scale(1, 0, 0, &values, values.len(), scale).expect("cuantiza");
            let back = t.dequantize();
            for (orig, rec) in values.iter().zip(back.iter()) {
                let bound = scale / 2.0 + f32::EPSILON * rec.abs();
                proptest::prop_assert!((orig - rec).abs() <= bound);
            }
            // saturación: fuera de ±127·s el resultado es exactamente ±127·s
            let t_hi = Tensor::quantize_with_scale(1, 0, 0, &[2.0_f32], 1, scale).expect("cuantiza");
            proptest::prop_assert_eq!(t_hi.dequantize()[0], 127.0_f32 * scale);
            let t_lo = Tensor::quantize_with_scale(1, 0, 0, &[-2.0_f32], 1, scale).expect("cuantiza");
            proptest::prop_assert_eq!(t_lo.dequantize()[0], -127.0_f32 * scale);
        }
    }

    #[test]
    fn roundtrip_con_escala_declarada() {
        // valores ON-GRID (múltiplos exactos de la escala): roundtrip exacto
        let vals = [0.5_f32, -0.25, 0.01, -0.5];
        let t = Tensor::quantize_with_scale(2, 2, 1, &vals, 4, 0.01).expect("cuantiza");
        assert_eq!(t.data, vec![50, -25, 1, -50]);
        let back = t.dequantize();
        for (orig, rec) in vals.iter().zip(back.iter()) {
            assert!((orig - rec).abs() <= 0.01 / 2.0 + f32::EPSILON * rec.abs());
        }
        assert_eq!(t.len(), 4);
    }

    #[test]
    fn saturacion_a_127() {
        let t =
            Tensor::quantize_with_scale(1, 0, 0, &[10.0_f32, -10.0], 2, 0.01).expect("cuantiza");
        assert_eq!(t.data, vec![127, -127]);
    }

    #[test]
    fn argmax_estable_primer_maximo() {
        assert_eq!(stable_argmax(&[1.0, 3.0, 3.0, 2.0]), 1);
        assert_eq!(stable_argmax(&[-1.0, -2.0]), 0);
    }

    #[test]
    fn escala_invalida_rechazada() {
        assert!(Tensor::quantize_with_scale(1, 0, 0, &[1.0], 1, 0.0).is_err());
        assert!(Tensor::quantize_with_scale(1, 0, 0, &[1.0], 1, f32::NAN).is_err());
        assert!(Tensor::quantize_with_scale(1, 0, 0, &[1.0], 5, 0.01).is_err());
    }
}
