#![no_main]
//! Fuzzing del parseo de activaciones Int8 (mandato §7, R-16):
//! NUNCA panic por entrada arbitraria. Revisado (bounds check explícito).
use libfuzzer_sys::fuzz_target;
use moev_core::int8::Tensor;

fuzz_target!(|data: &[u8]| {
    // límite para que el intérprete no agote el tiempo por entrada
    if data.len() < 8 || data.len() > 4096 {
        return;
    }
    // escala de 4 bytes LE; len de 4 bytes LE, ambos acotados por construcción
    let scale = f32::from_le_bytes(data[0..4].try_into().expect("ventana validada"));
    let len = usize::try_from(u32::from_le_bytes(data[4..8].try_into().expect("ventana validada")))
        .expect("u32→usize");
    let values_bytes = &data[8..];
    if len == 0 || len > values_bytes.len() / 4 || !(scale > 0.0) || !scale.is_finite() || scale > 1e6 {
        return;
    }
    let values: Vec<f32> = values_bytes[..len * 4]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().expect("chunks_exact da 4")))
        .collect();
    // jamás debe hacer panic: NaN/inf en la entrada no pueden colgar el motor
    if let Ok(t) = Tensor::quantize_with_scale(1, 0, 0, &values, len, scale) {
        let _ = t.dequantize();
        std::hint::black_box(t);
    }
});
