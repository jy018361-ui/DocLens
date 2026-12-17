#requires -Version 7
# Only run on a tag after the separate signing and verification steps.
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot/.."
$v=(Get-Content -Raw src-tauri/tauri.conf.json|ConvertFrom-Json).version
$tag="v$v"
if($env:GITHUB_REPOSITORY -cne 'jy018361-ui/DocLens' -or $env:GITHUB_REF -cne "refs/tags/$tag" -or $v -notmatch '^\d+\.\d+\.\d+$'){throw 'Invalid release context'}
$prefix="DocLens-$v-Windows-x64"
$zip="$prefix-Portable.zip"
$names=@($zip,"$prefix-Setup.exe","latest.json")
$checksums="SHA256-$v.txt"
$out=(Resolve-Path -LiteralPath '发布').Path
$manifest=Get-Content -LiteralPath "$out/latest.json" -Raw | ConvertFrom-Json
if($manifest.version -cne $v -or $manifest.size -ne (Get-Item "$out/$zip").Length -or $manifest.size -gt 256MB -or $manifest.sha256 -ne (Get-FileHash "$out/$zip").Hash){throw 'Manifest and archive must match'}
$lines=foreach($name in $names){
 (Get-FileHash -LiteralPath "$out/$name").Hash.ToLowerInvariant()+'  '+$name
}
$lines | Set-Content -LiteralPath "$out/$checksums" -Encoding ascii
$names+=$checksums
$files=foreach($name in $names){Join-Path $out $name}
$headers=@{Authorization="Bearer $env:GH_TOKEN";Accept="application/vnd.github+json";'User-Agent'='DocLens-publisher'}
$base="https://api.github.com/repos/$env:GITHUB_REPOSITORY/releases"
function Get-DocLensRelease([string]$Id){
 Invoke-RestMethod -Uri "$base/$Id" -Headers $headers -MaximumRedirection 0 -TimeoutSec 30
}
function Assert-DocLensRelease($Release){
 if($Release.tag_name -cne $tag -or $Release.assets.Count -ne $names.Count -or $Release.prerelease){throw 'Unexpected release metadata'}
 foreach($name in $names){
  $a=@($Release.assets|Where-Object name -CEQ $name)
  $hash='sha256:'+(Get-FileHash -LiteralPath "$out/$name").Hash.ToLowerInvariant()
  if($a.Count -ne 1 -or $a[0].state -ne 'uploaded' -or $a[0].size -ne (Get-Item "$out/$name").Length -or $a[0].digest -cne $hash){throw "Asset verification failed for $name"}
  Write-Output "Verified $name $hash"
 }
}
$last=Get-DocLensRelease 'latest'
if([semver]$v -le [semver]$last.tag_name.TrimStart('v')){throw 'Cannot overwrite or downgrade a release'}
$notes='默认 64K，可选 128K 和 256K。新增智能常驻、上下文缓存统计、会话记忆与固定业务口径。跨会话复用模型并清除旧上下文。32 GB 电脑建议使用 64K。沿用原有 Qwen 模型。Windows x64 · 首次安装可选 Setup.exe（含 WebView2 离线安装程序），已有 WebView2 可用 Portable.zip。模型单独下载或离线导入。0.4.0 及以前版本需手动升级一次或使用兼容的离线清单。0.4.1 起默认从 GitHub 检查签名更新。'
gh release create $tag --repo $env:GITHUB_REPOSITORY --verify-tag --draft --title "DocLens $v" --notes $notes --generate-notes @files
if($LASTEXITCODE){throw 'Could not upload draft assets'}
$drafts=@(Invoke-RestMethod -Uri "${base}?per_page=100" -Headers $headers -MaximumRedirection 0 -TimeoutSec 30 | ForEach-Object { $_ } | Where-Object { $_.tag_name -ceq $tag -and $_.draft })
if($drafts.Count -ne 1){throw 'Could not uniquely locate release draft'}
$id=$drafts[0].id
$release=Get-DocLensRelease $id
if(!$release.draft){throw 'Expected a draft'}
Assert-DocLensRelease $release
$last=Get-DocLensRelease 'latest'
if([semver]$v -le [semver]$last.tag_name.TrimStart('v')){throw 'Newer version published during upload'}
$null=Invoke-RestMethod -Uri "$base/$id" -Method Patch -Headers $headers -Body '{"draft":false,"make_latest":"true"}' -ContentType application/json -MaximumRedirection 0 -TimeoutSec 60
$live=Get-DocLensRelease 'latest'
Assert-DocLensRelease $live
if($live.draft -or $live.id -ne $id){throw 'Stable release did not become latest'}
Write-Output $live.html_url
