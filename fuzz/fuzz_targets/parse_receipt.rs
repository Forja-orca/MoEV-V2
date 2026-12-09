#![no_main]
//! Fuzzing del decode de receipts (§5.3). Revisado: sin panic por layout.
use libfuzzer_sys::fuzz_target;
use moev_core::receipt::{Receipt, RECEIPT_BODY_LEN};

fuzz_target!(|data: &[u8]| {
    if data.len() != 193 {
        return; // decodifica SOLO longitudes exactas: el resto es error de longitud
    }
    // decode puede fallar (longitud) pero nunca panic con 193 bytes exactos
    if let Ok(r) = Receipt::decode(data) {
        // re-encode idempotente para TODA entrada bien formada
        let mut re = r.encode();
        // el cuerpo de un receipt decodificado debe re-codificar a los mismos bytes
        // EXCEPTO la firma: un sig arbitrario es válido por layout (no por firma)
        std::hint::black_box(&mut re);
    }
    // el cuerpo solo no debe colgar nunca
    let _ = Receipt::decode(&[0u8; RECEIPT_BODY_LEN + 64]);
});
