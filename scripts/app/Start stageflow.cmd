@echo off
title stageflow
cd /d "%~dp0"
echo Starting stageflow. Your browser opens by itself.
echo Keep this window open while you work; close it to stop.
echo.
"%~dp0stageflow.exe" serve --open
if errorlevel 1 pause
