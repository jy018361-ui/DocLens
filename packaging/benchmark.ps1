#requires -Version 7
# Run only against fresh extractions. Never modifies an installed application.
param([string]$From='0.4.0',[string]$Feed='发布')
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot/.."
$version=(Get-Content src-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
$box=Join-Path $PSScriptRoot ('stage-'+[guid]::NewGuid().ToString('N'))
Write-Output $box
function Expand-DocLensTestPackage([string]$Number,[string]$Name){
 $zip=(Get-Item -LiteralPath "发布/DocLens-$Number-Windows-x64-Portable.zip").FullName
 $dest=Join-Path $box $Name
 [IO.Compression.ZipFile]::ExtractToDirectory($zip,$dest)
 $root=Join-Path $dest 'DocLens'
 New-Item -ItemType File -Path "$root/test-only.marker" | Out-Null
 return $root
}
function Measure-DocLensTestLaunch([string]$Folder,[string]$Scenario){
 $marker=Join-Path $Folder 'startup.json'
 if(Test-Path -LiteralPath $marker){Remove-Item -LiteralPath $marker}
 $env:DOCLENS_BENCH='1'
 $start=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
 $env:DOCLENS_START_MS="$start"
 $child=Start-Process -FilePath "$Folder/DocLens.exe" -WorkingDirectory $Folder -PassThru -WindowStyle Hidden
 try{
  for($i=0;$i -lt 900;$i++){
   Start-Sleep -Milliseconds 100
   if(Test-Path -LiteralPath $marker){break}
  }
  if(!(Test-Path -LiteralPath $marker)){throw "启动未在 90 秒内完成 $Scenario"}
  $v=Get-Content -LiteralPath $marker -Raw|ConvertFrom-Json
  if($v.version -ne $version -or $v.stages.Count -ne 5){throw "启动记录不全 $Scenario"}
  Write-Output "$Scenario $($v|ConvertTo-Json -Depth 6 -Compress)"
  if(!$child.WaitForExit(15000)){throw "程序未正常退出 $Scenario"}
  Start-Sleep -Milliseconds 850
 }finally{
  if(!$child.HasExited){$child.Kill($true)}
  Remove-Item Env:DOCLENS_BENCH,Env:DOCLENS_START_MS -ErrorAction SilentlyContinue
 }
}
$root=Expand-DocLensTestPackage $version 'fresh'
Measure-DocLensTestLaunch $root '首次解压'
Measure-DocLensTestLaunch $root '立即重开'
Set-Content -LiteralPath "$root/updates.path" -Value '\\127.0.0.1\DocLens-Unavailable-Test' -NoNewline
Measure-DocLensTestLaunch $root '不可达共享目录'
if($From){
 $old=Expand-DocLensTestPackage $From 'previous'
 New-Item -ItemType Directory -Path "$old/.doclens-update","$old/data","$old/models" | Out-Null
 Set-Content -LiteralPath "$old/data/keep.txt" -Value 'history' -NoNewline
 Set-Content -LiteralPath "$old/models/keep.txt" -Value 'local-model' -NoNewline
 Copy-Item -LiteralPath "$Feed/latest.json" -Destination "$old/.doclens-update/latest.json"
 Copy-Item -LiteralPath "$Feed/DocLens-$version-Windows-x64-Portable.zip" -Destination "$old/.doclens-update/payload.zip"
 Measure-DocLensTestLaunch $old "签名更新 $From 到 $version"
 foreach($f in 'DocLens.exe','assets/duckdb.exe'){
  if((Get-FileHash -LiteralPath "$old/$f").Hash -ne (Get-FileHash -LiteralPath "$root/$f").Hash){throw "升级文件不一致 $f"}
 }
 if((Get-Content "$old/data/keep.txt") -ne 'history' -or (Get-Content "$old/models/keep.txt") -ne 'local-model' -or (Test-Path "$old/.doclens-update")){throw '升级保留检查失败'}
}
