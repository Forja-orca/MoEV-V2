# RECOVERY.md — restauración del workspace MoEV (comandos exactos, sin prosa)

## 1. Restaurar el repo desde el tarball

```bash
cd /home/z/my-project/download
tar -xzf moev-backup-YYYYMMDD-HHMM.tar.gz   # sustituir por el nombre real
# o desde git: el árbol vive en el repo /home/z/my-project (rama main)
cd /home/z/my-project && git checkout main -- download/moev
```

## 2. Reinstalar el toolchain (se pierde entre sesiones: ~/.cargo no persiste)

```bash
sh /home/z/my-project/scripts/reinstall-toolchain.sh
# equivale a:
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable --profile minimal
. "$HOME/.cargo/env"
rustup toolchain install nightly --profile minimal --component miri
rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf x86_64-pc-windows-msvc aarch64-linux-android armv7-linux-androideabi
cargo install cargo-fuzz --locked
```

## 3. Re-extraer QEMU (se pierde: vive en /tmp)

```bash
python3 /home/z/my-project/scripts/get_qemu_static.py both
# binarios en /tmp/qemu-extract/{qemu-aarch64-static,qemu-arm-static}
```

## 4. Re-ejecutar las verificaciones (en orden)

```bash
cd /home/z/my-project/download/moev
. "$HOME/.cargo/env"
# T1: verificación completa (tests + clippy + fmt)
cargo test --release --all-targets
cargo clippy --all-targets -- -D warnings -W clippy::pedantic -W clippy::nursery
cargo fmt --all --check
# selftest x86_64 ejecutado (no solo compilado)
cargo run --release --bin moev -- selftest --data-dir /tmp/moev-x86 --k 4
# T2: Miri alcance declarado
sh /home/z/my-project/scripts/miri-scoped.sh > evidence/miri-scoped.log 2>&1
# T3: QEMU arm64/armv7
RUSTFLAGS="-C target-feature=+crt-static -C linker=rust-lld" cargo build --release --target aarch64-unknown-linux-musl -p moev-node
RUSTFLAGS="-C target-feature=+crt-static -C linker=rust-lld" cargo build --release --target armv7-unknown-linux-musleabihf -p moev-node
/tmp/qemu-extract/qemu-aarch64-static target/aarch64-unknown-linux-musl/release/moev selftest --data-dir /tmp/moev-arm64 --k 4
/tmp/qemu-extract/qemu-arm-static target/armv7-unknown-linux-musleabihf/release/moev selftest --data-dir /tmp/moev-armv7 --k 4
# T4: fuzzing 10^6 × 3
cd fuzz && cargo +nightly fuzz run parse_activation -- -runs=1000000 -max_len=4096
cargo +nightly fuzz run parse_receipt -- -runs=1000000 -max_len=4096
cargo +nightly fuzz run verify_merkle_proof -- -runs=1000000 -max_len=4096
```

## 5. Orquestador de toda la iteración (un solo comando)

```bash
sh /home/z/my-project/scripts/iteracion.sh > evidence/iteracion.log 2>&1
```

## 6. Subir a un host público (requiere CUENTA del operador)

```bash
cd /home/z/my-project/download/moev
git init -b main && git add -A && git commit -m "moev fase1"
# Codeberg:
git remote add codeberg https://codeberg.org/<USUARIO>/moev.git && git push -u codeberg main
# GitHub:
gh repo create moev --public --source . --remote origin --push
# alternativa sin gh: git bundle para transferir el repo completo:
git bundle create /home/z/my-project/download/moev.bundle --all
```
