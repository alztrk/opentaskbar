// Exercise the slow-recovery decision without touching Explorer or a real journal.
// From a Developer Command Prompt in the test output directory:
// cl /W4 /O2 <path>\watchdog_recovery_test.c user32.lib shell32.lib dwmapi.lib
//    ole32.lib oleaut32.lib uiautomationcore.lib uuid.lib /link /subsystem:console
#define UNICODE
#define _UNICODE
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <dwmapi.h>
#include <stdio.h>

static HWND testTray;
static BOOL testVisible;
static DWORD testCloaked;
static RECT testBounds = {0, 0, 1920, 1080};
static RECT testBar;
static WCHAR testProfile[MAX_PATH];

// Model a single Explorer tray and monitor. Keep the watchdog's own discovery,
// presentation checks and file reads in the test.
#define GetShellWindow() ((HWND)1)
#define GetWindowThreadProcessId(hwnd, pid) ((hwnd) ? (*(pid) = 1) : 0)
#define FindWindowExW(parent, after, name, text) ((after) ? NULL : testTray)
#define IsWindow(hwnd) ((hwnd) != NULL)
#define GetClassNameW(hwnd, name, size) (lstrcpynW(name, L"Shell_TrayWnd", size) != NULL)
#define IsWindowVisible(hwnd) (testVisible)
#define GetWindowRect(hwnd, rect) (*(rect) = testBar, TRUE)
#define DwmGetWindowAttribute(hwnd, attr, out, size) (*(DWORD *)(out) = testCloaked, S_OK)
#define MonitorFromWindow(hwnd, flags) ((HMONITOR)1)
#define GetMonitorInfoW(monitor, info) ((info)->rcMonitor = testBounds, TRUE)
#define SHGetFolderPathW(hwnd, id, token, flags, path) (wcscpy_s(path, MAX_PATH, testProfile) ? E_FAIL : S_OK)
#define WinMain watchdog_main_unused
#include "watchdog.c"
#undef WinMain

static int failures;

static void check(BOOL expected, const char *label) {
    if (PrimaryTrayIsHidden() != expected) {
        fprintf(stderr, "FAIL: %s\n", label);
        failures++;
    }
}

static void save_state(const WCHAR *path, const char *value) {
    FILE *file = NULL;
    if (_wfopen_s(&file, path, L"wb") || fputs(value, file) < 0 || fclose(file)) {
        fprintf(stderr, "Could not write test journal\n");
        exit(2);
    }
}

int main(void) {
    WCHAR temp[MAX_PATH], directory[MAX_PATH], path[WATCHDOG_PATH_CAPACITY];
    DWORD length = GetTempPathW(MAX_PATH, temp);
    if (!length || length >= MAX_PATH ||
        swprintf_s(testProfile, MAX_PATH, L"%sotb-retry-%lu", temp, GetCurrentProcessId()) < 0 ||
        !CreateDirectoryW(testProfile, NULL) ||
        swprintf_s(directory, MAX_PATH, L"%s\\OpenTaskbar", testProfile) < 0 ||
        !CreateDirectoryW(directory, NULL) ||
        swprintf_s(path, WATCHDOG_PATH_CAPACITY, L"%s\\taskbar-state.txt", directory) < 0) return 2;

    check(TRUE, "missing tray");
    testTray = (HWND)2;
    check(TRUE, "hidden tray without a journal");
    testVisible = TRUE;
    testBar = (RECT){0, 1080, 1920, 1120};
    check(FALSE, "off-screen without a journal");
    save_state(path, "1");
    check(FALSE, "user auto-hide");
    save_state(path, "0");
    check(TRUE, "visible flag but entirely off screen");
    testBar.top--;
    check(FALSE, "one-pixel strip still on screen");
    testBar = (RECT){0, 1040, 1920, 1080};
    check(FALSE, "presented tray");
    testCloaked = 1;
    save_state(path, "2");
    check(TRUE, "cloaked always-on-top tray");
    testCloaked = 0;
    check(FALSE, "tray returned while waiting");
    testCloaked = 1;
    save_state(path, "3");
    check(FALSE, "cloaked tray with user auto-hide");
    save_state(path, "");
    check(FALSE, "empty journal");
    save_state(path, "0bad");
    check(FALSE, "malformed journal");
    save_state(path, "4");
    check(FALSE, "unsupported state bits");

    if (!DeleteFileW(path) || !RemoveDirectoryW(directory) || !RemoveDirectoryW(testProfile)) return 2;
    return failures ? 1 : 0;
}
