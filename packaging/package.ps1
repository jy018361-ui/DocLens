#requires -Version 7
param([switch]$Setup,[switch]$BuildOnly,[string]$WebView = "$PSScriptRoot\deps\MicrosoftEdgeWebView2RuntimeInstallerX64.exe")
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot\.."
$version=(Get-Content 'src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json).version
$base="DocLens-$version-Windows-x64"
$out=Join-Path (Get-Location) '发布'
$staging=Join-Path $PSScriptRoot ('stage-'+[guid]::NewGuid().ToString('N'))
$root=Join-Path $staging 'DocLens'
New-Item -ItemType Directory -Force -Path $out,$root,"$root/assets","$root/llama","$root/notices" | Out-Null

# 只收集已知发布文件，绝不从运行时目录或用户配置拷贝。
Copy-Item -LiteralPath 'src-tauri/target/release/doclens.exe' -Destination "$root/DocLens.exe"
Copy-Item -LiteralPath 'packaging/使用说明.txt','packaging/公司内网部署说明.txt' -Destination $root
Copy-Item -LiteralPath 'packaging/公司内网部署说明.txt' -Destination "$out/DocLens-$version-公司内网部署说明.txt" -Force
if ((Get-FileHash -LiteralPath assets/duckdb.exe).Hash -ne 'B2B1E558A07C2A5978D01B52B1738B1573019B79B701E497A1A11631324CD924'){throw 'DuckDB 校验失败'}
foreach($name in 'duckdb.exe','PP-OCRv6_rec_small.onnx','PP-OCRv6_det_small.onnx','slanet-plus.onnx','onnxruntime.dll','onnxruntime_providers_shared.dll'){
 Copy-Item -LiteralPath "assets/$name" -Destination "$root/assets"
}
foreach($name in 'llama-server.exe','llama-server-impl.dll','llama-bench.exe','llama-bench-impl.dll','llama.dll','llama-common.dll','libomp.dll','mtmd.dll','ggml.dll','ggml-base.dll','LICENSE-LLVM-OpenMP'){
 Copy-Item -LiteralPath "assets/llama/$name" -Destination "$root/llama"
}
Copy-Item 'assets/llama/ggml-cpu-*.dll' "$root/llama"
$crt=Get-Item 'C:\Program Files*\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT' | Sort-Object FullName -Descending | Select-Object -First 1
if(!$crt){throw '找不到 Visual C++ x64 可再发行运行库'}
foreach($lib in 'msvcp140.dll','msvcp140_1.dll','vcruntime140.dll','vcruntime140_1.dll'){
 $src=Join-Path $crt.FullName $lib
 Copy-Item -LiteralPath $src -Destination $root
 Copy-Item -LiteralPath $src -Destination "$root/llama"
}
Copy-Item 'packaging/notices/*' "$root/notices"
$ort=Join-Path $HOME 'AppData/Local/Programs/Python/Python312/Lib/site-packages/onnxruntime'
if($BuildOnly){
 Copy-Item -LiteralPath 'packaging/deps/runtime/notices/ONNX-Runtime.txt','packaging/deps/runtime/notices/ONNX-ThirdParty.txt' -Destination "$root/notices"
}else{
 Copy-Item -LiteralPath "$ort/LICENSE" -Destination "$root/notices/ONNX-Runtime.txt"
 Copy-Item -LiteralPath "$ort/ThirdPartyNotices.txt" -Destination "$root/notices/ONNX-ThirdParty.txt"
}
$nodeLicenses=[Text.StringBuilder]::new()
$lock=Get-Content 'package-lock.json' -Raw | ConvertFrom-Json -AsHashtable
foreach($entry in $lock.packages.GetEnumerator()){
 if(!$entry.Key -or $entry.Value.dev -or !(Test-Path -LiteralPath $entry.Key)){continue}
 $null=$nodeLicenses.AppendLine("$($entry.Key) $($entry.Value.version) $($entry.Value.license)")
 foreach($item in Get-ChildItem -LiteralPath $entry.Key -File | Where-Object Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)'){
   $null=$nodeLicenses.AppendLine([IO.File]::ReadAllText($item.FullName))
 }
}
[IO.File]::WriteAllText("$root/notices/Frontend-Licenses.txt",$nodeLicenses.ToString())
foreach($dep in 'react','react-dom','scheduler','lucide-react','tailwindcss','@tauri-apps/api','react-markdown','remark-gfm'){
 $license=Get-ChildItem -LiteralPath "node_modules/$dep" -File | Where-Object Name -match '^LICENSE' | Select-Object -First 1
 if($license){Copy-Item -LiteralPath $license.FullName -Destination "$root/notices/$($dep.Replace('/','-')).txt"}
}
$meta=cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc --manifest-path src-tauri/Cargo.toml | ConvertFrom-Json -Depth 100
if($LASTEXITCODE){throw '读取依赖清单失败'}
$licenses=[Text.StringBuilder]::new()
$seen=@{}
foreach($pkg in $meta.packages | Sort-Object name,version){
 if(!$pkg.source){continue}
 $null=$licenses.AppendLine(("$($pkg.name) $($pkg.version)   $($pkg.license)   $($pkg.repository)"))
 $directory=Split-Path -Parent $pkg.manifest_path
 foreach($file in (Get-ChildItem -LiteralPath $directory -File | Where-Object Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)')){
  $txt=[IO.File]::ReadAllText($file.FullName)
  if(!$seen[$txt]){$seen[$txt]=[Collections.Generic.List[string]]::new()}
  $seen[$txt].Add($pkg.name+' '+$pkg.version)
 }
}
foreach($entry in $seen.GetEnumerator() | Sort-Object {$_.Value[0]}) {
 $null=$licenses.AppendLine().AppendLine(($entry.Value -join ', ')).AppendLine($entry.Key)
}
[IO.File]::WriteAllText("$root/notices/Rust-Licenses.txt",$licenses.ToString())
[IO.File]::WriteAllText("$PSScriptRoot/latest-stage.txt",$root)
$zip="$out/$base-Portable.zip"
$archive="$staging/$base-Portable.zip"
[IO.Compression.ZipFile]::CreateFromDirectory($root,$archive,[IO.Compression.CompressionLevel]::Optimal,$true,[Text.Encoding]::UTF8)
Copy-Item -LiteralPath $archive -Destination $zip -Force
$files=@($zip)
if($Setup){
 $sig=Get-AuthenticodeSignature -LiteralPath $WebView
 if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'CN=Microsoft Corporation,'){throw "请检查 WebView2 安装程序的微软签名 $($sig.Status)"}
 $filelist=Join-Path $staging "uninstall.nsh"
 $lines=foreach($file in Get-ChildItem -LiteralPath $root -File -Recurse){'Delete "$INSTDIR\'+[IO.Path]::GetRelativePath($root,$file.FullName)+'"'}
 $lines+=foreach($dir in Get-ChildItem -LiteralPath $root -Directory){'RMDir "$INSTDIR\'+$dir.Name+'"'}
 Set-Content -Encoding utf8BOM -LiteralPath $filelist -Value $lines
 $setupFile=Join-Path $out "$base-Setup.exe"
 $nsis=if($BuildOnly){Join-Path ${env:ProgramFiles(x86)} 'NSIS/makensis.exe'}else{"$env:LOCALAPPDATA/tauri/NSIS/makensis.exe"}
 & $nsis /V3 /INPUTCHARSET UTF8 "/DAPPVERSION=$version" "/DWEBVIEW=$((Resolve-Path $WebView).Path)" "/DPAYLOAD=$root" "/DFILELIST=$filelist" "/DOUT=$setupFile" 'packaging/setup.nsi'
 if($LASTEXITCODE){throw '安装程序生成失败'}
 $files+=$setupFile
}
if($BuildOnly){Get-Item -LiteralPath $files | Format-Table Name,Length;return}
& "$PSScriptRoot/sign-update.ps1"
$files+="$out/latest.json"
Get-FileHash -LiteralPath $files | ForEach-Object { $_.Hash.ToLower()+'  '+(Split-Path -Leaf $_.Path) } | Set-Content "$out/SHA256.txt" -Encoding ascii
Copy-Item -LiteralPath "$out/SHA256.txt" -Destination "$out/SHA256-$version.txt"
Get-Item -LiteralPath $files | Format-Table Name,Length

