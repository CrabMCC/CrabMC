@echo off
setlocal
set APP_HOME=%~dp0
set WRAPPER_JAR=%APP_HOME%gradle\wrapper\gradle-wrapper.jar

if exist "%WRAPPER_JAR%" (
    if defined JAVA_HOME (
        "%JAVA_HOME%\bin\java.exe" -jar "%WRAPPER_JAR%" %*
    ) else (
        java -jar "%WRAPPER_JAR%" %*
    )
    exit /b %ERRORLEVEL%
)

where gradle >nul 2>nul
if %ERRORLEVEL%==0 (
    gradle -p "%APP_HOME%" %*
    exit /b %ERRORLEVEL%
)

echo Neither gradle\wrapper\gradle-wrapper.jar nor a system 'gradle' executable was found. 1>&2
exit /b 1
