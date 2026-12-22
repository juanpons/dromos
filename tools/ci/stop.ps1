# Stops dromos-ci on Pc, and its runner with it; no other distribution. A job running at that
# moment is cancelled. Run on Pc:
#   powershell -ExecutionPolicy Bypass -File $HOME\dromos-ci\stop.ps1
& wsl.exe --terminate dromos-ci
