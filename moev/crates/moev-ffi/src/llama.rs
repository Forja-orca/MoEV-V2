//! Bindings FFI a llama.cpp **PINADO** (bootstrap P3, commit `7de1119…`).
//!
//! Transcripción EXACTA de las firmas de `include/llama.h` del commit pineado
//! (verificada contra el header en el momento de escribir el binding; si el
//! pin cambia, este fichero se revisa contra el nuevo header — el build.rs
//! enlaza contra las libs estáticas que ese build produce).
//!
//! Contrato de determinismo (B2, iter-18): threads=1 en todo el contexto
//! (`n_threads = n_threads_batch = 1`), greedy puro en Rust con la MISMA
//! regla de argmax estable del motor (`moev_core::int8::stable_argmax`) y
//! seed implícita (greedy no muestrea). Dos instancias sobre el mismo GGUF
//! en la misma máquina producen así logits bit a bit idénticos.
//!
//! Este módulo solo compila con la feature `llama` (feature `real-model` del
//! test de integración). Sin artefactos en disco el crate compila igual y el
//! test se SALTA con mensaje claro: sin modelo real NO se afirma nada.

#![allow(clippy::missing_errors_doc)]

use std::ffi::CString;
use std::fmt;
use std::path::Path;

// ── Tipos opacos del header (punteros opacos — no se desreferencian) ────────
/// `struct llama_model` — opaco.
#[repr(C)]
pub struct LlamaModelRaw {
    _private: [u8; 0],
}
/// `struct llama_context` — opaco.
#[repr(C)]
pub struct LlamaContextRaw {
    _private: [u8; 0],
}
/// `struct llama_vocab` — opaco.
#[repr(C)]
pub struct LlamaVocabRaw {
    _private: [u8; 0],
}
/// `struct llama_batch_ext` — opaco (API ext nueva del pin).
#[repr(C)]
pub struct LlamaBatchExtRaw {
    _private: [u8; 0],
}
/// `llama_memory_t` = `struct llama_memory_i *` — opaco.
type LlamaMemory = *mut std::os::raw::c_void;
/// `llama_pos` (header línea 68): `typedef int32_t llama_pos`.
pub type LlamaPos = i32;
/// `llama_token` (header línea 69): `typedef int32_t llama_token`.
pub type LlamaToken = i32;

/// `llama_progress_callback` (header): `bool (*)(float, void *)`.
type LlamaProgressCallback = Option<unsafe extern "C" fn(f32, *mut std::os::raw::c_void) -> bool>;
/// Callbacks opacos que este binding SIEMPRE deja en NULL (los constructors
/// C de defaults los traen a NULL; solo necesitan tamaño/ABI correcto).
type OpaqueCallback = Option<unsafe extern "C" fn()>;

/// Transcripción EXACTA de `struct llama_model_params` (header del pin):
/// mismo orden de campos, misma familia de tipos. Los enums del header
/// (`llama_split_mode`, `llama_load_mode`, `llama_lazy_mode`) llegan como
/// `c_int`: este binding nunca los construye — usa los defaults del
/// constructor C y solo toca `n_gpu_layers`.
#[repr(C)]
struct LlamaModelParams {
    devices: *mut *mut std::os::raw::c_void,
    tensor_buft_overrides: *const std::os::raw::c_void,
    n_gpu_layers: i32,
    split_mode: i32,
    load_mode: i32,
    lazy_mode: i32,
    main_gpu: i32,
    tensor_split: *const f32,
    progress_callback: LlamaProgressCallback,
    progress_callback_user_data: *mut std::os::raw::c_void,
    kv_overrides: *const std::os::raw::c_void,
    vocab_only: bool,
    check_tensors: bool,
    use_extra_bufts: bool,
    no_host: bool,
    no_alloc: bool,
    load_mtp: bool,
}

/// Transcripción EXACTA de `struct llama_context_params` (header del pin),
/// campo por campo en orden (los enums como `c_int`, callbacks como
/// punteros-opacos de 8 B con defaults NULL del constructor C).
#[repr(C)]
struct LlamaContextParams {
    n_ctx: u32,
    n_batch: u32,
    n_ubatch: u32,
    n_seq_max: u32,
    n_rs_seq: u32,
    n_outputs_max: u32,
    n_outputs_max_per_seq: u32,
    n_threads: i32,
    n_threads_batch: i32,
    ctx_type: i32,
    rope_scaling_type: i32,
    pooling_type: i32,
    attention_type: i32,
    flash_attn_type: i32,
    rope_freq_base: f32,
    rope_freq_scale: f32,
    yarn_ext_factor: f32,
    yarn_attn_factor: f32,
    yarn_beta_fast: f32,
    yarn_beta_slow: f32,
    yarn_orig_ctx: u32,
    cb_eval: OpaqueCallback,
    cb_eval_user_data: *mut std::os::raw::c_void,
    type_k: i32,
    type_v: i32,
    moe_cache_size: usize,
    moe_cache_cpu_share: f32,
    abort_callback: LlamaAbortCallback,
    abort_callback_data: *mut std::os::raw::c_void,
    embeddings: bool,
    offload_kqv: bool,
    no_perf: bool,
    op_offload: bool,
    swa_full: bool,
    kv_unified: bool,
    samplers: *mut std::os::raw::c_void,
    n_samplers: usize,
    ctx_other: *mut LlamaContextRaw,
}

/// `ggml_abort_callback`: `bool (*)(void *)`.
type LlamaAbortCallback = Option<unsafe extern "C" fn(*mut std::os::raw::c_void) -> bool>;

/// `enum llama_process_type` del header (DECODE = 1).
const LLAMA_PROCESS_TYPE_DECODE: i32 = 1;

extern "C" {
    fn llama_backend_init();
    fn llama_model_default_params() -> LlamaModelParams;
    fn llama_context_default_params() -> LlamaContextParams;
    fn llama_model_load_from_file(
        path_model: *const std::os::raw::c_char,
        params: LlamaModelParams,
    ) -> *mut LlamaModelRaw;
    fn llama_model_free(model: *mut LlamaModelRaw);
    fn llama_init_from_model(
        model: *mut LlamaModelRaw,
        params: LlamaContextParams,
    ) -> *mut LlamaContextRaw;
    fn llama_free(ctx: *mut LlamaContextRaw);
    fn llama_model_get_vocab(model: *const LlamaModelRaw) -> *const LlamaVocabRaw;
    fn llama_vocab_n_tokens(vocab: *const LlamaVocabRaw) -> i32;
    fn llama_vocab_is_eog(vocab: *const LlamaVocabRaw, token: LlamaToken) -> bool;
    fn llama_tokenize(
        vocab: *const LlamaVocabRaw,
        text: *const std::os::raw::c_char,
        text_len: i32,
        tokens: *mut LlamaToken,
        n_tokens_max: i32,
        add_special: bool,
        parse_special: bool,
    ) -> i32;
    fn llama_batch_ext_init(ctx: *mut LlamaContextRaw) -> *mut LlamaBatchExtRaw;
    fn llama_batch_ext_free(batch: *mut LlamaBatchExtRaw);
    fn llama_batch_ext_clear(batch: *mut LlamaBatchExtRaw);
    fn llama_batch_ext_add_token(batch: *mut LlamaBatchExtRaw, seq_id: i32, id: LlamaToken) -> i32;
    fn llama_batch_ext_set_pos(
        batch: *mut LlamaBatchExtRaw,
        idx: i32,
        pos: *const LlamaPos,
    ) -> bool;
    fn llama_batch_ext_set_output_logits(batch: *mut LlamaBatchExtRaw, idx: i32) -> bool;
    fn llama_process(ctx: *mut LlamaContextRaw, ptype: i32, batch: *mut LlamaBatchExtRaw) -> i32;
    fn llama_synchronize(ctx: *mut LlamaContextRaw);
    fn llama_get_logits_ith(ctx: *mut LlamaContextRaw, i: i32) -> *mut f32;
    fn llama_n_ctx(ctx: *const LlamaContextRaw) -> u32;
    fn llama_get_memory(ctx: *const LlamaContextRaw) -> LlamaMemory;
    fn llama_memory_clear(mem: LlamaMemory, data: bool);
}

/// Errores del camino FFI (sin `panic!` en el camino normal: el test del
/// comité reporta BIT_A_BIT_FAIL/CAUSA, no explota).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlamaError {
    /// El GGUF no cargó (ruta inválida, fichero corrupto, ABI distinta).
    Load(String),
    /// La tokenización falló o el texto excede el buffer de dos fases.
    Tokenize(String),
    /// `llama_process` devolvió error (contexto sin memoria, batch inválido).
    Decode(String),
    /// `llama_get_logits_ith` devolvió NULL (sin logits habilitados).
    Logits(String),
}

impl fmt::Display for LlamaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(p) => write!(f, "carga de modelo falló: {p}"),
            Self::Tokenize(m) => write!(f, "tokenización falló: {m}"),
            Self::Decode(c) => write!(f, "llama_process DECODE error {c}"),
            Self::Logits(m) => write!(f, "logits no disponibles: {m}"),
        }
    }
}

impl std::error::Error for LlamaError {}

/// Modelo REAL cargado vía FFI: una carga de GGUF + un contexto propio con
/// KV cache propio (un "nodo" del comité). Determinista por construcción:
/// threads=1, greedy en Rust, posiciones gestionadas secuencialmente desde 0.
///
/// El struct implementa [`moev_core::model::Model`]: el comité lo consume
/// por el MISMO trait que `TinyModel` — esa es la integración T1.
pub struct QwenModel {
    model: *mut LlamaModelRaw,
    ctx: *mut LlamaContextRaw,
    batch: *mut LlamaBatchExtRaw,
    vocab: *const LlamaVocabRaw,
    n_vocab: usize,
    n_ctx: usize,
    pos: LlamaPos,
    logits: Vec<f32>,
    /// Último error de FFI (para que el trait `Model`, que no devuelve
    /// `Result`, no oculte fallos: el test lo consulta con `take_error`).
    last_error: Option<LlamaError>,
}

// SAFETY: el API de llama.cpp es thread-safe por instancia en cuanto a la
// carga; aquí cada QwenModel posee modelo+contexto+batch EXCLUSIVOS y solo
// se mueven entre hilos (nunca comparten punteros). El uso es single-thread
// por instancia (determinismo B2).
unsafe impl Send for QwenModel {}

impl QwenModel {
    /// Carga el GGUF en `path` con un contexto de `n_ctx` tokens. CPU puro
    /// (`n_gpu_layers = 0`), threads=1 (determinismo B2), KV f16 por defecto
    /// del constructor C.
    ///
    /// # Errors
    /// [`LlamaError::Load`] si la ruta no es UTF-8 o llama.cpp devuelve NULL.
    pub fn load(path: &Path, n_ctx: u32) -> Result<Self, LlamaError> {
        Self::load_with_gpu_layers(path, n_ctx, 0)
    }

    /// Carga el GGUF en `path` descargando hasta `n_gpu_layers` capas a GPU
    /// (`0` = CPU puro determinista `B2`; `99` = offload completo en CUDA).
    ///
    /// # Errors
    /// [`LlamaError::Load`] si `n_gpu_layers < 0`, la ruta no es UTF-8 o
    /// llama.cpp devuelve NULL.
    pub fn load_with_gpu_layers(
        path: &Path,
        n_ctx: u32,
        n_gpu_layers: i32,
    ) -> Result<Self, LlamaError> {
        if n_gpu_layers < 0 {
            return Err(LlamaError::Load(format!(
                "n_gpu_layers inválido ({n_gpu_layers}); debe ser >= 0"
            )));
        }
        // iter-63: inicialización única del backend C (evita carrera en carga concurrente).
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| unsafe { llama_backend_init() });
        let cpath = CString::new(path.as_os_str().to_string_lossy().as_bytes())
            .map_err(|_| LlamaError::Load(format!("ruta con NUL interno: {}", path.display())))?;
        // SAFETY: llamadas FFI con structs transcritos del header del pin;
        // los params salen del constructor C y solo se ajustan los campos
        // documentados (n_gpu_layers, contexto, threads). `cpath` vive durante
        // la llamada.
        let mut mparams = unsafe { llama_model_default_params() };
        mparams.n_gpu_layers = n_gpu_layers;
        mparams.check_tensors = true;
        let mut cparams = unsafe { llama_context_default_params() };
        let eff_ctx = n_ctx.clamp(1, 131_072);
        let eff_batch = eff_ctx.min(512);
        cparams.n_ctx = eff_ctx;
        cparams.n_batch = eff_batch;
        cparams.n_ubatch = eff_batch;
        cparams.n_seq_max = 1;
        cparams.n_threads = 1; // B2: determinismo — un solo hilo
        cparams.n_threads_batch = 1;
        let model = unsafe { llama_model_load_from_file(cpath.as_ptr(), mparams) };
        if model.is_null() {
            return Err(LlamaError::Load(path.display().to_string()));
        }
        let ctx = unsafe { llama_init_from_model(model, cparams) };
        if ctx.is_null() {
            unsafe { llama_model_free(model) };
            return Err(LlamaError::Load(format!(
                "{} (contexto n_ctx={n_ctx} no construible)",
                path.display()
            )));
        }
        let vocab = unsafe { llama_model_get_vocab(model) };
        if vocab.is_null() {
            unsafe {
                llama_free(ctx);
                llama_model_free(model);
            }
            return Err(LlamaError::Load(format!(
                "{} (vocabulario NULL)",
                path.display()
            )));
        }
        let n_vocab = unsafe { llama_vocab_n_tokens(vocab) };
        if n_vocab <= 0 {
            unsafe {
                llama_free(ctx);
                llama_model_free(model);
            }
            return Err(LlamaError::Load(format!(
                "{} (n_vocab inválido: {n_vocab})",
                path.display()
            )));
        }
        let batch = unsafe { llama_batch_ext_init(ctx) };
        if batch.is_null() {
            unsafe {
                llama_free(ctx);
                llama_model_free(model);
            }
            return Err(LlamaError::Load(path.display().to_string()));
        }
        Ok(Self {
            model,
            ctx,
            batch,
            vocab,
            n_vocab: usize::try_from(n_vocab).unwrap_or(0),
            n_ctx: usize::try_from(unsafe { llama_n_ctx(ctx) }).unwrap_or(0),
            pos: 0,
            logits: Vec::new(),
            last_error: None,
        })
    }

    /// Tokeniza `text` (BOS por modelo vía `add_special=true`, sin tokens
    /// especiales en el cuerpo). Dos fases según el contrato del header:
    /// negativo = nº de tokens necesarios.
    ///
    /// # Errors
    /// [`LlamaError::Tokenize`] si el vocabulario rechaza el texto.
    pub fn tokenize(&self, text: &str) -> Result<Vec<LlamaToken>, LlamaError> {
        let ctext =
            CString::new(text).map_err(|_| LlamaError::Tokenize("texto con NUL interno".into()))?;
        let len = i32::try_from(ctext.as_bytes().len())
            .map_err(|_| LlamaError::Tokenize("texto excede i32::MAX bytes".into()))?;
        // Fase 1: sonda de tamaño (el header devuelve el negativo necesario).
        let needed = unsafe {
            llama_tokenize(
                self.vocab,
                ctext.as_ptr(),
                len,
                std::ptr::null_mut(),
                0,
                true,
                false,
            )
        };
        let n = if needed < 0 {
            let pos = needed
                .checked_neg()
                .ok_or_else(|| LlamaError::Tokenize("sonda devolvió i32::MIN (overflow)".into()))?;
            usize::try_from(pos).map_err(|_| LlamaError::Tokenize("tamaño inválido".into()))?
        } else {
            usize::try_from(needed).unwrap_or(0)
        };
        if needed <= 0 && n == 0 {
            return Err(LlamaError::Tokenize(format!(
                "sonda devolvió {needed} (texto vacío o vocabulario inválido)"
            )));
        }
        let mut out = vec![0_i32; n.max(1)];
        let max_toks = i32::try_from(out.len())
            .map_err(|_| LlamaError::Tokenize("demasiados tokens (> i32::MAX)".into()))?;
        // Fase 2: tokenización real al buffer dimensionado.
        let written = unsafe {
            llama_tokenize(
                self.vocab,
                ctext.as_ptr(),
                len,
                out.as_mut_ptr(),
                max_toks,
                true,
                false,
            )
        };
        if written < 0 {
            return Err(LlamaError::Tokenize(format!(
                "fase 2 devolvió {written} (buffer {n} insuficiente)"
            )));
        }
        out.truncate(usize::try_from(written).unwrap_or(0));
        Ok(out)
    }

    /// ¿El token es fin-de-generación según el vocabulario del modelo?
    #[must_use]
    pub fn is_eog(&self, token: LlamaToken) -> bool {
        // SAFETY: vocab válido por construcción del struct (no nulo).
        unsafe { llama_vocab_is_eog(self.vocab, token) }
    }

    /// Vuelca el KV cache (nueva sesión sobre la misma carga). La posición
    /// vuelve a 0; los logits anteriores quedan marcados como no disponibles.
    pub fn reset(&mut self) {
        // SAFETY: ctx válido; comprobamos puntero no nulo antes de limpiar KV.
        unsafe {
            let mem = llama_get_memory(self.ctx);
            if !mem.is_null() {
                llama_memory_clear(mem, false);
            }
        }
        self.pos = 0;
        self.logits.clear();
    }

    /// nº de tokens de contexto efectivo (el construido, no el pedido).
    #[must_use]
    pub const fn n_ctx(&self) -> usize {
        self.n_ctx
    }

    /// Avanza UN token por el contexto (decodificación secuencial, la ruta
    /// determinista de B2) y deja los logits disponibles.
    ///
    /// # Errors
    /// [`LlamaError::Decode`] si `llama_process` no devuelve 0.
    pub fn step(&mut self, token: LlamaToken) -> Result<(), LlamaError> {
        if token < 0 || usize::try_from(token).map_or(true, |t| t >= self.n_vocab) {
            return Err(LlamaError::Decode(format!(
                "token fuera de rango: {token} (n_vocab={})",
                self.n_vocab
            )));
        }
        if self.pos >= i32::try_from(self.n_ctx).unwrap_or(i32::MAX) {
            return Err(LlamaError::Decode(format!(
                "KV lleno: pos {} >= n_ctx {} (llama a reset() o sube n_ctx)",
                self.pos, self.n_ctx
            )));
        }
        // SAFETY: batch propio reutilizable (clear→add→set_pos→set_logits→
        // process); los índices salen de `add_token` y la posición es un
        // i32 secuencial bajo el n_ctx validado arriba.
        unsafe {
            llama_batch_ext_clear(self.batch);
            let idx = llama_batch_ext_add_token(self.batch, 0, token);
            if idx < 0 {
                return Err(LlamaError::Decode(format!("add_token → {idx}")));
            }
            let pos = self.pos;
            if !llama_batch_ext_set_pos(self.batch, idx, &pos) {
                return Err(LlamaError::Decode(format!("set_pos idx {idx} falló")));
            }
            if !llama_batch_ext_set_output_logits(self.batch, idx) {
                return Err(LlamaError::Decode(format!(
                    "set_output_logits idx {idx} falló"
                )));
            }
            let rc = llama_process(self.ctx, LLAMA_PROCESS_TYPE_DECODE, self.batch);
            if rc != 0 {
                return Err(LlamaError::Decode(format!("{rc} (pos {})", self.pos)));
            }
            llama_synchronize(self.ctx);
            let ptr = llama_get_logits_ith(self.ctx, -1);
            if ptr.is_null() {
                return Err(LlamaError::Logits("get_logits_ith(-1) = NULL".into()));
            }
            // SAFETY: tras `llama_synchronize`, el header garantiza n_vocab
            // floats contiguos válidos para el último token con logits.
            let slice = std::slice::from_raw_parts(ptr, self.n_vocab);
            self.logits.clear();
            self.logits.extend_from_slice(slice);
        }
        self.pos += 1;
        Ok(())
    }

    /// Último error de FFI (y lo limpia). El camino del trait `Model` no
    /// devuelve `Result`; el test del comité consulta esto para reportar
    /// la CAUSA exacta de un BIT_A_BIT_FAIL en vez de afirmar nada.
    pub fn take_error(&mut self) -> Option<LlamaError> {
        self.last_error.take()
    }

    /// Bytes canónicos del estado actual: dominio `moev-qwen-state-v1`,
    /// posición LE + logits LE. Dosa instancias con el mismo GGUF y la misma
    /// secuencia de tokens producen EXACTAMENTE estos bytes (contrato T1).
    #[must_use]
    pub fn canonical_state(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(18 + 4 + self.logits.len() * 4);
        out.extend_from_slice(b"moev-qwen-state-v1");
        out.extend_from_slice(&self.pos.to_le_bytes());
        for v in &self.logits {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// Extrae la huella compacta `TOPLOC` de los `k` logits de mayor magnitud (`PR-K`).
    #[must_use]
    pub fn toploc_proof(&self, k: usize) -> moev_core::toploc::TopLocProof {
        moev_core::toploc::extract_toploc(&self.logits, k)
    }

    /// Construye la prueba polinómica `TPLC1` sobre $\mathbb{F}_{2^{31}-1}$ (`PR-K`).
    ///
    /// # Errors
    /// [`moev_core::CoreError`] si los logits están vacíos o `k` es inválido.
    pub fn toploc_poly_proof(
        &self,
        k: usize,
    ) -> Result<moev_core::toploc::TopLocPolyProof, moev_core::CoreError> {
        let proof = self.toploc_proof(k);
        moev_core::toploc::TopLocPolyProof::from_proof(&proof)
    }
}

impl Drop for QwenModel {
    fn drop(&mut self) {
        // SAFETY: punteros propios y no nulos (invariantes del struct); el
        // orden libera batch → contexto → modelo, el inverso de la creación.
        unsafe {
            llama_batch_ext_free(self.batch);
            llama_free(self.ctx);
            llama_model_free(self.model);
        }
    }
}

impl fmt::Debug for QwenModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QwenModel")
            .field("n_vocab", &self.n_vocab)
            .field("n_ctx", &self.n_ctx)
            .field("pos", &self.pos)
            .finish_non_exhaustive()
    }
}

/// Integración T1 (iter-19): `QwenModel` implementa el MISMO trait `Model`
/// que `TinyModel` — el comité consume pesos reales por la interfaz del
/// motor, sin caminos especiales. En error FFI: logits vacíos + slot de
/// error (nada de pánicos ni afirmaciones silenciosas).
impl moev_core::model::Model for QwenModel {
    fn name(&self) -> &'static str {
        "qwen2.5-0.5b-instruct-q2_k (llama.cpp 7de1119 FFI)"
    }

    fn vocab_len(&self) -> usize {
        self.n_vocab
    }

    fn step(&mut self, token: usize) {
        self.last_error = None;
        // R-16: el vocabulario de Qwen2.5 (151.936) cabe holgado en i32; el
        // truncamiento solo dispara con entradas inválidas, que caen al
        // camino de error de abajo.
        let tok = i32::try_from(token).unwrap_or(-1);
        if let Err(e) = QwenModel::step(self, tok) {
            self.last_error = Some(e);
            self.logits.clear();
        }
    }

    fn logits(&self) -> &[f32] {
        &self.logits
    }

    fn canonical_state(&self) -> Vec<u8> {
        QwenModel::canonical_state(self)
    }
}
