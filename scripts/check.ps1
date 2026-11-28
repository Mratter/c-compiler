$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$previousCargoHome = $env:CARGO_HOME
Push-Location $root
try {
    & docker version --format '{{.Server.Version}}'
    if ($LASTEXITCODE) { throw 'Start the Docker Desktop Linux engine, then rerun this script.' }
    & "$PSScriptRoot/fetch.ps1"
    $cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
    if (!$cargo) { $cargo = Join-Path $env:USERPROFILE '.cargo/bin/cargo.exe' }
    $env:CARGO_HOME = Join-Path $root 'target/cargo-home'
    & $cargo test --locked -- --test-threads=4
    if ($LASTEXITCODE) { throw 'Rust tests failed' }
    $target = 'x86_64-unknown-linux-musl'
    & $cargo build --locked --target $target
    if ($LASTEXITCODE) { throw 'Linux compiler build failed' }
    & $cargo build --locked --release --target $target
    if ($LASTEXITCODE) { throw 'Linux release compiler build failed' }
    $meta = & $cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cargo metadata failed' }
    $binary = Join-Path $meta.target_directory "$target/debug/$($meta.packages[0].name)"
    $release = Join-Path $meta.target_directory "$target/release/$($meta.packages[0].name)"
    $image = (Get-Content -Raw "$PSScriptRoot/image.txt").Trim()
    & docker run --rm --pull=never --platform linux/amd64 --cpus 4 --memory 4g --memory-swap 4g --network none `
        --mount "type=bind,source=$root,target=/repo,readonly" `
        --mount "type=bind,source=$binary,target=/compiler,readonly" `
        --mount "type=bind,source=$release,target=/compiler-release,readonly" `
        --mount "type=bind,source=$root/results,target=/results" `
        $image python3 -u -B /repo/scripts/suites.py
    if ($LASTEXITCODE) { throw 'Linux suite runner failed' }
    & $cargo build --locked
    if ($LASTEXITCODE) { throw 'Windows compiler build failed' }
    $rustc = Join-Path (Split-Path $cargo) 'rustc.exe'
    $sysroot = & $rustc --print sysroot
    if ($LASTEXITCODE) { throw 'Rust sysroot lookup failed' }
    & python -B "$PSScriptRoot/wasm_suites.py" (Join-Path $meta.target_directory "debug/$($meta.packages[0].name).exe") $sysroot
    if ($LASTEXITCODE) { throw 'WebAssembly suite runner failed' }
    & $cargo build --locked --release --target wasm32-unknown-unknown
    if ($LASTEXITCODE) { throw 'Browser compiler build failed' }
    & python -B "$PSScriptRoot/build_web.py" (Join-Path $meta.target_directory "debug/$($meta.packages[0].name).exe") `
        (Join-Path $meta.target_directory "wasm32-unknown-unknown/release/$($meta.packages[0].name).wasm") $sysroot
    if ($LASTEXITCODE) { throw 'Playground asset build failed' }
    & python -B "$PSScriptRoot/tour.py" (Join-Path $meta.target_directory "debug/$($meta.packages[0].name).exe")
    if ($LASTEXITCODE) { throw 'Pipeline tour verification failed' }
    & python -B "$PSScriptRoot/browser.py"
    if ($LASTEXITCODE) { throw 'Browser playground verification failed' }
    & python "$PSScriptRoot/benchmark_report.py"
    if ($LASTEXITCODE) { throw 'Benchmark report generation failed' }
    & python -B "$PSScriptRoot/report.py"
    if ($LASTEXITCODE) { throw 'README and PROGRESS table generation failed' }
} finally {
    $env:CARGO_HOME = $previousCargoHome
    Pop-Location
}
