//! build.rs de `moev-ffi`: enlaza llama.cpp **PINADO** cuando la feature
//! `llama` está activa. Sin artefactos → no enlaza nada (el crate compila
//! igual; el módulo `llama` queda vacío y el test de integración se salta
//! con mensaje claro: sin modelo real NO se afirma nada).
//!
//! Búsqueda del build (primero que exista con `src/libllama.a` o `.so`):
//! 1. `$MOEV_LLAMA_BUILD`           — explícito (bootstrap/gates lo fijan)
//! 2. `$MOEV_CACHE/llama.cpp/build` — el layout del paso P3 de bootstrap.sh
//! 3. `~/.kv-cache/llama.cpp/build` — caché durable del sandbox
//! 4. `/tmp/kv/moev-cache/llama.cpp/build` — default de bootstrap.sh

use std::env;
use std::path::{Path, PathBuf};

#[allow(clippy::too_many_lines)]
fn main() {
    println!("cargo:rerun-if-env-changed=MOEV_LLAMA_BUILD");
    println!("cargo:rerun-if-env-changed=MOEV_CACHE");
    println!("cargo:rerun-if-env-changed=HOME");
    if env::var_os("CARGO_FEATURE_LLAMA").is_none() {
        return; // sin la feature `llama` no se enlaza nada
    }
    let Some(dir) = llama_build_dir() else {
        println!(
            "cargo:warning=moev-ffi: feature `llama` activa pero no hay build de llama.cpp \
             (fija MOEV_LLAMA_BUILD); el test de modelo real se saltará"
        );
        return;
    };
    if cfg!(windows) {
        let src_rel = dir.join("src/Release");
        let ggml_rel = dir.join("ggml/src/Release");
        if src_rel.join("llama.lib").is_file() && ggml_rel.join("ggml.lib").is_file() {
            println!("cargo:rustc-link-search=native={}", src_rel.display());
            println!("cargo:rustc-link-search=native={}", ggml_rel.display());
            println!("cargo:rustc-link-lib=static=llama");
            println!("cargo:rustc-link-lib=dylib=advapi32");
            for name in ["ggml", "ggml-cpu", "ggml-base"] {
                println!("cargo:rustc-link-lib=static={name}");
            }
            return;
        }
    }
    let libs = collect_static_libs(&dir);
    if libs.is_empty() {
        println!(
            "cargo:warning=moev-ffi: build de llama.cpp en {} sin libs estáticas",
            dir.display()
        );
        return;
    }
    println!(
        "cargo:rustc-link-search=native={}",
        dir.join("src").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        dir.join("ggml/src").display()
    );
    // Orden de enlace estático: dependientes antes que dependencias —
    // llama → ggml (umbrella) → backends/variantes → ggml-base.
    println!("cargo:rustc-link-lib=static=llama");
    let cuda_lib = dir.join("ggml/src/ggml-cuda/libggml-cuda.a");
    let has_cuda = cuda_lib.is_file();
    if has_cuda {
        println!(
            "cargo:rustc-link-search=native={}",
            dir.join("ggml/src/ggml-cuda").display()
        );
    }
    let rpc_lib = dir.join("ggml/src/ggml-rpc/libggml-rpc.a");
    let has_rpc = rpc_lib.is_file();
    if has_rpc {
        println!(
            "cargo:rustc-link-search=native={}",
            dir.join("ggml/src/ggml-rpc").display()
        );
    }
    // Orden de enlace estático en GNU ld (izquierda -> derecha):
    // llama → backends/variantes (ggml-cuda, ggml-rpc, ggml-cpu, …) → ggml-base.
    for name in &libs {
        if name != "ggml-base" {
            println!("cargo:rustc-link-lib=static={name}");
        }
    }
    if has_cuda {
        println!("cargo:rustc-link-lib=static=ggml-cuda");
    }
    if has_rpc {
        println!("cargo:rustc-link-lib=static=ggml-rpc");
    }
    if libs.iter().any(|n| n == "ggml-base") {
        println!("cargo:rustc-link-lib=static=ggml-base");
    }
    // El core de llama.cpp es C++ (GCC): libstdc++ + libs de sistema.
    println!("cargo:rustc-link-lib=dylib=stdc++");
    // ggml-cpu del pin compila con OpenMP (GGML_OPENMP default ON) → libgomp
    println!("cargo:rustc-link-lib=dylib=gomp");
    if has_cuda {
        for path in [
            "/usr/local/cuda/lib64",
            "/usr/local/cuda/lib64/stubs",
            "/usr/lib/x86_64-linux-gnu",
        ] {
            if Path::new(path).is_dir() {
                println!("cargo:rustc-link-search=native={path}");
            }
        }
        for cuda_dep in ["cudart", "cublas", "cublasLt", "cuda"] {
            println!("cargo:rustc-link-lib=dylib={cuda_dep}");
        }
        // Si llama.cpp autodetectó NCCL al compilar ggml-cuda (p. ej. Colab),
        // el enlace estático exige `-lnccl`. Solo añadimos si libnccl.so* existe.
        if ["/usr/local/cuda/lib64", "/usr/lib/x86_64-linux-gnu"]
            .iter()
            .any(|p| {
                std::fs::read_dir(p)
                    .into_iter()
                    .flatten()
                    .filter_map(std::result::Result::ok)
                    .any(|e| e.file_name().to_string_lossy().starts_with("libnccl.so"))
            })
        {
            println!("cargo:rustc-link-lib=dylib=nccl");
        }
    }
    println!("cargo:rustc-link-lib=dylib=m");
    println!("cargo:rustc-link-lib=dylib=pthread");
    println!("cargo:rustc-link-lib=dylib=dl");
}

/// Búsqueda del directorio de LIBS ESTÁTICAS de llama.cpp (primero que
/// exista con `src/libllama.a`; el build compartido del P3 no sirve para
/// enlazado estático):
/// 1. `$MOEV_LLAMA_BUILD` — explícito (bootstrap/gates lo fijan)
/// 2. `$MOEV_CACHE/llama.cpp/build-static` — paso P3b de bootstrap.sh
/// 3. `~/.kv-cache/llama.cpp/build-static` — caché durable del sandbox
/// 4. `/tmp/kv/moev-cache/llama.cpp/build-static` — default de bootstrap.sh
fn llama_build_dir() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = env::var("MOEV_LLAMA_BUILD") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(cache) = env::var("MOEV_CACHE") {
        candidates.push(PathBuf::from(cache).join("llama.cpp/build-static"));
    }
    if let Some(home) = env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join(".kv-cache/llama.cpp/build-static"));
    }
    // iter-63 (supply-chain): no se busca en rutas /tmp escribibles por todos.
    let found = candidates
        .into_iter()
        .find(|d| d.join("src/libllama.a").is_file() || d.join("src/Release/llama.lib").is_file());
    if let Some(ref d) = found {
        println!(
            "cargo:rerun-if-changed={}",
            d.join("src/libllama.a").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            d.join("src/Release/llama.lib").display()
        );
    }
    found
}

/// Nombres de las libs estáticas ggml producidas por el build del pin
/// (sin el prefijo `lib`): `ggml`, `ggml-base`, `ggml-cpu`, variantes CPU…
/// El orden es el de `readdir` ordenado alfabético invertido para que
/// `ggml-base` quede al final (las variantes dependen de base).
/// `.a` es la extensión canónica (y case-sensitive) de los ar de Linux:
/// allow justificado para el lint de comparación de extensiones.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn collect_static_libs(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("ggml/src"))
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|f| f.starts_with("libggml") && f.ends_with(".a"))
        .map(|f| {
            f.trim_start_matches("lib")
                .trim_end_matches(".a")
                .to_string()
        })
        .collect();
    names.sort();
    names.reverse();
    names
}
