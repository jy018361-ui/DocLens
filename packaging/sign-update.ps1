#requires -Version 7
param([switch]$Initialize,[switch]$CIKey,[string]$OutputDirectory)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
if(!$OutputDirectory){$OutputDirectory=Join-Path $root '发布'}
$vault=Join-Path $env:LOCALAPPDATA 'DocLens-Release'
$key=Join-Path $vault 'signing-p256.dpapi'
$pub=Join-Path $root 'src-tauri/update.pub'
$ec=[Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
try {
 if($CIKey){
   if($Initialize -or !$env:DOCLENS_CI_P256 -or $env:GITHUB_ACTIONS -ne 'true'){throw '缺少 CI 签名配置'}
   $pub=Join-Path $root 'src-tauri/update-ci.pub'
   $secret=[Convert]::FromBase64String($env:DOCLENS_CI_P256)
   Remove-Item Env:DOCLENS_CI_P256
   $used=0
   $ec.ImportPkcs8PrivateKey($secret,[ref]$used)
 } elseif($Initialize) {
   if((Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath $pub)){throw '密钥已存在，不能覆盖'}
   New-Item -ItemType Directory -Force -Path $vault | Out-Null
   $sealed=[Security.Cryptography.ProtectedData]::Protect($ec.ExportPkcs8PrivateKey(),$null,'CurrentUser')
   [IO.File]::WriteAllBytes($key,$sealed)
 } else {
   $secret=[Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($key),$null,'CurrentUser')
   $used=0
   $ec.ImportPkcs8PrivateKey($secret,[ref]$used)
 }
 $point=$ec.ExportParameters($false).Q
 $public=[Convert]::ToHexString([byte[]](@(4)+$point.X+$point.Y))
 if($Initialize){[IO.File]::WriteAllText($pub,$public); Write-Output '已生成当前 Windows 用户专用的更新签名密钥'; return}
 if([IO.File]::ReadAllText($pub).Trim() -cne $public){throw '签名密钥与客户端公钥不匹配'}
 $v=(Get-Content -LiteralPath "$root/src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json).version
 if($v -notmatch '^\d+\.\d+\.\d+$'){throw '仅签发稳定版本'}
 $zip=Get-Item -LiteralPath "$OutputDirectory/DocLens-$v-Windows-x64-Portable.zip"
 $sha=(Get-FileHash -LiteralPath $zip.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
 $data=[Text.Encoding]::UTF8.GetBytes("DocLens/windows-x64/v$v/$($zip.Length)/$sha")
 $signature=$ec.SignData($data,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.DSASignatureFormat]::IeeeP1363FixedFieldConcatenation)
 $manifest=[ordered]@{version=$v;size=$zip.Length;sha256=$sha;signature=[Convert]::ToHexString($signature)}
 [IO.File]::WriteAllText("$OutputDirectory/latest.json",($manifest|ConvertTo-Json -Compress))
 Write-Output "已签发 DocLens $v 更新清单"
} finally {
 if($secret){[Array]::Clear($secret,0,$secret.Length)}
 $ec.Dispose()
}
