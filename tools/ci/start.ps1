# Starts dromos-ci on Pc, and so its runner. WSL stops a distribution once no Windows process
# holds it open, so a hidden wsl.exe holds it until stop.ps1; it is started through WMI so that
# it outlives an SSH session. Run on Pc:
#   powershell -ExecutionPolicy Bypass -File $HOME\dromos-ci\start.ps1
$cmd = "$env:WINDIR\System32\wsl.exe -d dromos-ci --exec /bin/sleep infinity"
$r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $cmd }
if ($r.ReturnValue -ne 0) { Write-Host "could not start wsl.exe (WMI returned $($r.ReturnValue))"; exit 1 }
Start-Sleep 8
& wsl.exe -d dromos-ci --exec systemctl is-active gitea-runner
