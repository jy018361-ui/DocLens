#requires -Version 7
# Sign an identical verified CI ZIP for clients which predate the GitHub key.
$ErrorActionPreference='Stop'
Set-Location -LiteralPath "$PSScriptRoot/.."
$v=(Get-Content src-tauri/tauri.conf.json -Raw|ConvertFrom-Json).version
$manifest=Get-Content -LiteralPath 发布/latest.json -Raw|ConvertFrom-Json
if($v -notmatch '^\d+\.\d+\.\d+$' -or $v -cne $manifest.version -or $manifest.size -gt 256MB){throw '版本或大小错误'}
$name="DocLens-$v-Windows-x64-Portable.zip"
$src=Get-Item -LiteralPath "发布/$name"
$hash=(Get-FileHash -LiteralPath $src.FullName).Hash.ToLowerInvariant()
if($src.Length -ne $manifest.size -or $hash -cne $manifest.sha256){throw '文件与签名清单不一致'}
$pub=(Get-Content src-tauri/update-ci.pub -Raw).Trim()
if($pub -notmatch '^04[0-9a-f]{128}$'){throw 'CI 公钥格式错误'}
$params=[Security.Cryptography.ECParameters]::new()
$params.Curve=[Security.Cryptography.ECCurve+NamedCurves]::nistP256
$point=[Security.Cryptography.ECPoint]::new()
$point.X=[Convert]::FromHexString($pub.Substring(2,64))
$point.Y=[Convert]::FromHexString($pub.Substring(66,64))
$params.Q=$point
$ec=[Security.Cryptography.ECDsa]::Create($params)
try{
 $data=[Text.Encoding]::UTF8.GetBytes("DocLens/windows-x64/v$v/$($src.Length)/$hash")
 if(!$ec.VerifyData($data,[Convert]::FromHexString($manifest.signature),[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.DSASignatureFormat]::IeeeP1363FixedFieldConcatenation)){throw 'CI 清单验签失败'}
}finally{$ec.Dispose()}
$dir=New-Item -ItemType Directory -Path "发布/旧版过渡更新-$v"
Copy-Item -LiteralPath $src.FullName -Destination $dir.FullName
& "$PSScriptRoot/sign-update.ps1" -OutputDirectory $dir.FullName
Write-Output $dir.FullName
