pub(super) const VERIFY: &str = r#"
$ErrorActionPreference='Stop'
$old=Get-AuthenticodeSignature -LiteralPath $env:S_TARGET
$new=Get-AuthenticodeSignature -LiteralPath $env:S_NEW
if($old.Status -ne 'Valid' -or $new.Status -ne 'Valid' -or $old.SignerCertificate.Thumbprint -ne $new.SignerCertificate.Thumbprint){throw 'Schim requires valid signatures from the same certificate. For unsigned builds or certificate changes, manually install a trusted release.'}
if((Get-FileHash -LiteralPath $env:S_NEW -Algorithm SHA256).Hash -ne $env:S_HASH){throw 'Checksum mismatch'}
"#;
pub(super) fn relaunch_script() -> String {
    format!(
        "{}\n{}\n{}",
        r#"
Wait-Process -Id $env:S_PID -ErrorAction SilentlyContinue
try {
"#,
        VERIFY,
        r#"
$backup=$env:S_NEW+'.bak'
[IO.File]::Replace($env:S_NEW,$env:S_TARGET,$backup)
try {
$p=Start-Process -FilePath $env:S_TARGET -ArgumentList '--restart' -PassThru
if($p.WaitForExit(3000)){throw 'Schim exited at startup'}
} catch {
[IO.File]::Replace($backup,$env:S_TARGET,$env:S_NEW)
Remove-Item -LiteralPath $env:S_NEW -ErrorAction SilentlyContinue
throw
}
Remove-Item -LiteralPath $backup -ErrorAction SilentlyContinue
} catch {
$reason=$_.Exception.Message
Remove-Item -LiteralPath $env:S_NEW -ErrorAction SilentlyContinue
try {
Start-Process -FilePath $env:S_TARGET -ArgumentList '--restart'
} catch {
$reason += " Restart failed: $($_.Exception.Message)"
}
# Notification is best effort and must never delay the recovery launch.
try {
(New-Object -ComObject WScript.Shell).Popup("Schim update failed: $reason",15,"Schim",16)
} catch {
Write-Warning $reason
}
}
"#
    )
}

#[test]
fn both_launches_pass_restart_without_interpolating_paths() {
    let script = relaunch_script();
    let launches: Vec<_> = script
        .lines()
        .filter(|line| line.contains("Start-Process"))
        .collect();
    assert_eq!(launches.len(), 2);
    assert!(launches.iter().all(|line| {
        line.contains("Start-Process -FilePath $env:S_TARGET -ArgumentList '--restart'")
    }));
    assert!(script.contains(VERIFY));
}
