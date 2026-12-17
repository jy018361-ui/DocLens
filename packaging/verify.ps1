#requires -Version 7
param([switch]$Setup,[switch]$BuildOnly)
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot\.."
$version=(Get-Content 'src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json).version
$base="DocLens-$version-Windows-x64"
$check=Join-Path $PSScriptRoot ("验收 测试-"+[guid]::NewGuid().ToString('N'))
$root=Join-Path $check 'DocLens'
$exe=Join-Path $root 'DocLens.exe'
$zip=(Get-Item "发布/$base-Portable.zip").FullName
[IO.Compression.ZipFile]::ExtractToDirectory($zip,$check)
if(!(Test-Path $exe) -or (Get-ChildItem $check -Recurse -File | Where-Object { $_.Name -match '\.(gguf|part|sqlite.*|tmp|pdf|xlsx?|log|ini|py|pdb)$' })){throw '包内容异常'}
$payload=Get-ChildItem $root -Recurse -File
foreach($file in $payload){
 if($file.Extension -in '.txt','.html','.json' -and (Select-String -LiteralPath $file.FullName -SimpleMatch -Pattern $HOME -Quiet)){throw "个人路径 $file"}
}
if($Setup){
 $extract=Join-Path $check '单文件解包'
 $setupFile=(Get-Item "发布/$base-Setup.exe").FullName
 $proc=Start-Process -FilePath $setupFile -ArgumentList "/S /EXTRACTONLY /D=$extract" -WindowStyle Hidden -Wait -PassThru
 if($proc.ExitCode){throw "安装包解包失败 $($proc.ExitCode)"}
 if((Get-FileHash "$extract/WebView2.exe").Hash -ne (Get-FileHash 'packaging/deps/MicrosoftEdgeWebView2RuntimeInstallerX64.exe').Hash){ throw '运行库不匹配' }
 foreach($file in $payload){
  $rel=[IO.Path]::GetRelativePath($root,$file.FullName)
  if((Get-FileHash $file.FullName).Hash -ne (Get-FileHash -LiteralPath (Join-Path $extract $rel)).Hash){throw "安装包内容不匹配 $rel"}
 }
 Write-Output "安装包与便携版全部 $($payload.Count) 个程序文件一致，WebView2 校验通过"
}
# Cargo's build layout differs by Rust version. Resolve the actual test binary from Cargo metadata.
$artifacts = cargo test --locked --offline --release --manifest-path src-tauri/Cargo.toml --no-run --message-format=json
if($LASTEXITCODE){throw '测试程序编译失败'}
$tests=@(foreach($line in $artifacts){
 if($line -notmatch '"executable":\s*"'){continue}
 $entry=$line|ConvertFrom-Json -AsHashtable
 if($entry.reason -eq 'compiler-artifact' -and $entry.target.name -eq 'doclens' -and $entry.profile.test -and $entry.executable){$entry.executable}
})
if($tests.Count -ne 1 -or !(Test-Path -LiteralPath $tests[0] -PathType Leaf)){throw '无法确定 Cargo 测试程序'}
$test=Get-Item -LiteralPath $tests[0]
$env:PATH="$env:SystemRoot\System32;$env:SystemRoot"
& "$root/llama/llama-server.exe" --version
if($LASTEXITCODE){throw '本地推理引擎加载失败'}
& "$root/llama/llama-bench.exe" --version
if($LASTEXITCODE){throw '本机测速引擎加载失败'}
# 从刚解压的 assets 目录加载动态库与模型，样例仅在临时验收目录中加入。
Copy-Item -LiteralPath assets/sample.png,assets/sample.pdf -Destination "$root/assets"
$testFlags=@('--test-threads=1','--skip','live_github_release','--skip','live_ms_ranges','--skip','live_gitcode_ranges','--skip','release_update_smoke')
if(Test-Path assets/fixtures/bundle.zip){
 Copy-Item -LiteralPath assets/fixtures -Destination "$root/assets" -Recurse
 $testFlags+='--include-ignored'
}
$testdir=New-Item -ItemType Directory -Path "$root/tests"
Copy-Item -LiteralPath $test.FullName -Destination "$root/tests/check.exe"
Copy-Item "$root/*.dll" "$root/tests"
Push-Location $testdir
try{ & ./check.exe @testFlags | Out-Host; if($LASTEXITCODE){throw '测试失败'}}finally{Pop-Location}
if($BuildOnly){
 Copy-Item -LiteralPath "$root/tests/check.exe" -Destination "发布/update-check.exe"
 return
}
$trial=Join-Path $check "update-test"
New-Item -ItemType Directory -Path $trial,"$trial/models","$trial/data" |Out-Null
New-Item -ItemType File -Path "$trial/test-only.marker","$trial/models/dummy.gguf","$trial/data/keep.txt"|Out-Null
Copy-Item -LiteralPath $test.FullName -Destination "$trial/DocLens.exe"
Copy-Item "$root/*.dll" $trial
$env:DOCLENS_TEST_FEED=(Get-Item 发布).FullName
& "$trial/DocLens.exe" release_update_smoke --ignored --nocapture | Out-Host
if($LASTEXITCODE){throw '签名更新自测失败'}
Set-Content "$PSScriptRoot/last-check.txt" $check
Write-Output $check


