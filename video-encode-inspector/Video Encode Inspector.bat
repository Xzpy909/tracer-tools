@echo off
rem Starts the inspector with the installed Python if that has the packages of requirements.txt.
rem Otherwise the first start makes a Python environment in .venv and installs them there.
cd /d "%~dp0"
if exist ".venv\ready" goto own
python -c "import av, numpy, webview; assert int(numpy.__version__.split('.')[0]) >= 2 and int(av.__version__.split('.')[0]) >= 14 and webview.FileDialog" >nul 2>nul || goto own
start "" pythonw main.py %*
exit /b 0
:own
if not exist ".venv\ready" (
  echo Setting up, this happens once...
  py -3 -m venv .venv 2>nul || python -m venv .venv || goto failed
  ".venv\Scripts\python.exe" -m pip install --quiet --disable-pip-version-check -r requirements.txt || goto failed
  echo ok> ".venv\ready"
)
start "" ".venv\Scripts\pythonw.exe" main.py %*
exit /b 0
:failed
echo.
echo The setup failed. Python 3.11 or newer is needed.
pause
exit /b 1
