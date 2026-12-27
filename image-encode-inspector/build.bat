@echo off
rem Builds EncodeInspector.exe and encoders\tracers.exe in this folder.
rem Needs Rust (https://rustup.rs, with the MSVC build tools), CMake and Perl; nasm makes AVIF several times faster.
rem To build only the tracers again, use the Tracers menu of the inspector.
setlocal
cd /d "%~dp0"

where cargo >nul 2>nul || (
  echo Rust is not installed. Get it from https://rustup.rs and run this again.
  goto :fail
)
rem CMake and Perl build libaom; CMake also builds SVT-AV1-HDR and downloads jpegli
call crates\aom\find_tools.bat || goto :fail

rem nasm's installer does not always put it on PATH: look in its usual folders too
where nasm >nul 2>nul || for %%d in ("%ProgramFiles%\NASM" "%LOCALAPPDATA%\bin\NASM" "%LOCALAPPDATA%\Programs\NASM") do if exist "%%~d\nasm.exe" set "PATH=%%~d;%PATH%"
set FEAT=
where nasm >nul 2>nul && set FEAT=--features simd
if "%FEAT%"=="" echo nasm not found: aom, SVT-AV1-HDR and mozjpeg without their assembly (the same files, slower). Get it with: winget install nasm

cargo build --release %FEAT% || goto :fail
pushd tracers
cargo build --release || (popd & goto :fail)
popd
if not exist encoders mkdir encoders
copy /y target\release\EncodeInspector.exe . >nul || goto :fail
copy /y tracers\target\release\tracers.exe encoders\ >nul || goto :fail
echo.
echo Done: EncodeInspector.exe
exit /b 0

:fail
echo.
echo Build failed.
pause
exit /b 1
