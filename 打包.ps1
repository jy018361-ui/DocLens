#requires -Version 7
param([switch]$Release,[switch]$Setup)
$ErrorActionPreference='Stop'
Set-Location -LiteralPath $PSScriptRoot
if($Setup){$Release=$true}
$profileName=if($Release){'release'}else{'debug'}
$env:TAURI_CONFIG='{}'
if(!(Test-Path node_modules)){npm ci; if($LASTEXITCODE){throw '依赖安装失败'}}
npm run build
if($LASTEXITCODE){throw '前端编译失败'}
cargo build --locked --manifest-path src-tauri/Cargo.toml --profile $(if($Release){'release'}else{'dev'})
if($LASTEXITCODE){throw '后端编译失败'}
if($Release){
 node packaging/smoke.cjs
 if($LASTEXITCODE){throw '会话界面测试失败'}
 cargo test --locked --release --manifest-path src-tauri/Cargo.toml
 if($LASTEXITCODE){throw '发布测试失败'}
 & "$PSScriptRoot\packaging\package.ps1" -Setup:$Setup
 & "$PSScriptRoot\packaging\verify.ps1" -Setup:$Setup
 return
}
New-Item -ItemType Directory -Force -Path portable/assets,portable/llama,portable/models | Out-Null
Copy-Item "src-tauri/target/$profileName/doclens.exe" portable/DocLens.exe -Force
Copy-Item assets/duckdb.exe,assets/*.onnx,assets/onnxruntime*.dll portable/assets -Force
Copy-Item assets/llama/*.dll,assets/llama/llama-server.exe,assets/llama/llama-bench.exe,assets/llama/LICENSE* portable/llama -Force
Copy-Item 使用说明.txt portable -Force
$files = 'portable/DocLens.exe','portable/assets','portable/llama','portable/使用说明.txt'
Compress-Archive -Path $files -DestinationPath DocLens-Windows-x64.zip -Force


