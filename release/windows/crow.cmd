@rem Starts crow from cmd or PowerShell. --launcher lets crow.exe start its window in the background,
@rem so the command returns instead of waiting for crow to exit.
@"%~dp0..\crow.exe" --launcher %*
