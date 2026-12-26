//! `moev placement`: plan de colocación intra-nodo (`PLAN1`, iter-80).
//!
//! Lee la cabecera `GGUF` (sin cargar pesos), calcula el plan determinista y
//! lo imprime con su `plan_hash`. No ejecuta ningún modelo ni prueba cómputo:
//! es un compromiso de colocación verificable.

use moev_core::placement::{estimate_cost, CostProfile};
use moev_prefill::{
    cost_inputs, llama_server_args, plan_intranode, read_gguf_header, summarize_model, NodeBudget,
    MIB,
};
use std::path::{Path, PathBuf};

const GIB: u64 = 1024 * MIB;

/// Opciones de línea de comandos de `moev placement`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opts {
    pub models: Vec<PathBuf>,
    pub id: String,
    pub vram_gib: u64,
    pub ram_gib: u64,
    pub reserve_mib: u64,
    pub ctx: u32,
    pub prompt_tokens: u32,
    pub kv_bytes: u64,
    pub cpu_share_bps: u16,
    pub ple: Option<String>,
    pub out: Option<PathBuf>,
}

fn num<T: std::str::FromStr>(flag: &str, v: Option<&String>) -> Result<T, String> {
    v.ok_or_else(|| format!("{flag} requiere un valor"))?
        .parse::<T>()
        .map_err(|_| format!("{flag}: valor numérico inválido"))
}

/// Parsea los argumentos posteriores a `placement`.
///
/// # Errors
/// Devuelve un mensaje si falta un valor, hay una opción desconocida o
/// falta `--model`.
pub fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        id: "model".into(),
        ctx: 4096,
        prompt_tokens: 512,
        reserve_mib: 1024,
        ..Opts::default()
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--model" => o
                .models
                .push(PathBuf::from(it.next().ok_or("--model requiere ruta")?)),
            "--id" => o.id.clone_from(it.next().ok_or("--id requiere valor")?),
            "--vram-gib" => o.vram_gib = num("--vram-gib", it.next())?,
            "--ram-gib" => o.ram_gib = num("--ram-gib", it.next())?,
            "--reserve-mib" => o.reserve_mib = num("--reserve-mib", it.next())?,
            "--ctx" => o.ctx = num("--ctx", it.next())?,
            "--prompt-tokens" => o.prompt_tokens = num("--prompt-tokens", it.next())?,
            "--kv-bytes" | "--kv-bytes-per-token" => o.kv_bytes = num("--kv-bytes", it.next())?,
            "--cpu-share-bps" => o.cpu_share_bps = num("--cpu-share-bps", it.next())?,
            "--ple" => o.ple = Some(it.next().ok_or("--ple requiere ruta")?.clone()),
            "--out" => o.out = Some(PathBuf::from(it.next().ok_or("--out requiere ruta")?)),
            other => return Err(format!("opción desconocida: {other}")),
        }
    }
    if o.models.is_empty() {
        return Err("falta --model RUTA.gguf (repetible para shards)".into());
    }
    if o.cpu_share_bps > 10_000 {
        return Err("--cpu-share-bps debe estar en 0..=10000".into());
    }
    Ok(o)
}

/// Ejecuta el planificador y devuelve el texto del informe.
///
/// # Errors
/// Error de lectura `GGUF`, split incompleto o presupuesto insuficiente.
pub fn run(o: &Opts) -> Result<String, String> {
    let mut headers = o
        .models
        .iter()
        .map(|p| read_gguf_header(Path::new(p)).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(ple) = &o.ple {
        let ple_path = Path::new(ple);
        if !o.models.iter().any(|m| m == ple_path) {
            headers.push(read_gguf_header(ple_path).map_err(|e| e.to_string())?);
        }
    }
    let summary = summarize_model(&headers).map_err(|e| format!("{e:?}"))?;
    let budget = NodeBudget {
        vram_bytes: o.vram_gib * GIB,
        ram_bytes: o.ram_gib * GIB,
        reserve_vram_bytes: o.reserve_mib * MIB,
        ctx_tokens: o.ctx,
        kv_bytes_per_token: o.kv_bytes,
        moe_cache_cpu_share_bps: o.cpu_share_bps,
    };
    let plan = plan_intranode(&o.id, &summary, &budget).map_err(|e| format!("{e:?}"))?;
    let hash = plan.plan_hash_hex().map_err(|e| e.to_string())?;
    let inputs = cost_inputs(&plan, &summary, o.prompt_tokens);
    let profile = CostProfile::for_architecture(&summary.architecture);
    let estimate = estimate_cost(&plan, &inputs, &profile).map_err(|e| e.to_string())?;
    if let Some(path) = &o.out {
        let bytes = plan.encode_signed().map_err(|e| e.to_string())?;
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let first = o.models[0].display().to_string();
    let args = llama_server_args(&plan, &first, o.ple.as_deref()).map_err(|e| e.to_string())?;
    Ok(format!(
        "PLAN1 model_id={} arch={} blocks={} moe_layers={}\n\
         gpu_layers={} n_cpu_moe={} moe_cache_mib={}\n\
         vram_planned_mib={} ram_planned_mib={}\n\
         ttft_ms={} bottleneck={} gpu_compute_ms={} ram_experts_ms={}\n\
         vram_with_baseline_mib={} ram_with_overhead_mib={} ram_private_mib={} kv_total_mib={}\n\
         fits_vram_with_baseline={} fits_ram_with_overhead={} fits_ram_private={}\n\
         cost_profile={}\n\
         plan_hash={hash}\n\
         llama-server {}\n",
        plan.model_id,
        plan.architecture,
        plan.block_count,
        plan.moe_layer_count,
        plan.gpu_layers,
        plan.n_cpu_moe,
        plan.moe_cache_mib,
        plan.vram_planned_bytes / MIB,
        plan.ram_planned_bytes / MIB,
        estimate.ttft_ms,
        estimate.bottleneck.as_str(),
        estimate.gpu_compute_ms,
        estimate.ram_experts_ms,
        estimate.vram_with_baseline_bytes / MIB,
        estimate.ram_with_overhead_bytes / MIB,
        estimate.ram_private_bytes / MIB,
        estimate.kv_total_bytes / MIB,
        estimate.fits_vram_with_baseline,
        estimate.fits_ram_with_overhead,
        estimate.fits_ram_private,
        profile.as_str(),
        args.join(" ")
    ))
}

/// Punto de entrada de la CLI. Devuelve el código de salida.
#[must_use]
pub fn run_cli(args: &[String]) -> i32 {
    let rest = args.get(2..).unwrap_or(&[]);
    match parse(rest).and_then(|o| run(&o)) {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(e) => {
            eprintln!("ERROR placement: {e}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parse_requiere_model() {
        assert!(parse(&v(&["--vram-gib", "6"])).is_err());
    }

    #[test]
    fn parse_ok_y_desconocida() {
        let o = parse(&v(&[
            "--model",
            "a.gguf",
            "--vram-gib",
            "6",
            "--ctx",
            "8192",
        ]))
        .unwrap();
        assert_eq!((o.vram_gib, o.ctx, o.models.len()), (6, 8192, 1));
        assert_eq!(o.prompt_tokens, 512);
        let o = parse(&v(&["--model", "a.gguf", "--prompt-tokens", "2081"])).unwrap();
        assert_eq!(o.prompt_tokens, 2081);
        assert!(parse(&v(&["--model", "a.gguf", "--x"])).is_err());
        assert!(parse(&v(&["--model", "a.gguf", "--cpu-share-bps", "10001"])).is_err());
    }

    #[test]
    fn run_falla_cerrado_si_no_existe() {
        let o = parse(&v(&["--model", "no-existe.gguf"])).unwrap();
        assert!(run(&o).is_err());
    }
}
