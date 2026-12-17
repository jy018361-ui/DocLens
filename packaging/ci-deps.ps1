#requires -Version 7
# Run only in a clean GitHub-hosted Windows checkout.
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot/.."
if($env:GITHUB_ACTIONS -ne 'true' -or $env:GITHUB_REPOSITORY -ne 'jy018361-ui/DocLens' -or (Test-Path assets)){throw '需要全新构建目录'}
$deps=(New-Item -ItemType Directory -Path 'packaging/deps').FullName
$base='DocLens-0.4.0-Windows-x64-Setup.exe'
gh release download v0.4.0 --repo $env:GITHUB_REPOSITORY --pattern $base --dir $deps
Remove-Item Env:GH_TOKEN -ErrorAction SilentlyContinue
if($LASTEXITCODE -or (Get-FileHash -LiteralPath "$deps/$base").Hash -ne 'adaf2f228f761e9c52473b3f2588aea89c3d0d2290ae0c4396d543c4f8ef4cd8'){throw '基础运行库校验失败'}
$dist=Join-Path $deps 'runtime'
$p=Start-Process -FilePath "$deps/$base" -ArgumentList "/S /EXTRACTONLY /D=$dist" -WindowStyle Hidden -PassThru -Wait
if($p.ExitCode){throw '基础运行库解压失败'}
Copy-Item -LiteralPath "$dist/assets" -Destination assets -Recurse
Copy-Item -LiteralPath "$dist/llama" -Destination assets/llama -Recurse
Copy-Item -LiteralPath "$dist/WebView2.exe" -Destination "$deps/MicrosoftEdgeWebView2RuntimeInstallerX64.exe"
Copy-Item -LiteralPath packaging/sample.png -Destination assets/sample.png
python -m pip install --disable-pip-version-check PyMuPDF python-docx python-pptx openpyxl Pillow
if($LASTEXITCODE){throw '测试依赖安装失败'}
python packaging/fixtures.py
if($LASTEXITCODE){throw '模拟样本准备失败'}
$nsis=Join-Path ${env:ProgramFiles(x86)} 'NSIS/makensis.exe'
if(!(Test-Path -LiteralPath $nsis)){
 choco install nsis -y --no-progress
 if($LASTEXITCODE){throw '安装 NSIS 失败'}
}
if(!(Test-Path -LiteralPath $nsis)){throw '找不到 NSIS'}
