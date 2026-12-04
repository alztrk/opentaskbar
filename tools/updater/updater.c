#define UNICODE
#define _UNICODE
#include <windows.h>
#include <bcrypt.h>
#include <shellapi.h>
#include <wchar.h>
#include <stdlib.h>
#include <string.h>

#define UPDATER_PATH_CAP 2048
#define GRACEFUL_WAIT_MS 12000
#define SWAP_RETRIES     25
#define SWAP_SLEEP_MS    200
#define SHA256_SIZE      32
#define MAX_PAYLOAD_SIZE (128LL * 1024 * 1024)

typedef struct {
    DWORD pid;
} CloseEnumCtx;

static BOOL CALLBACK ClosePidWindowsProc(HWND hwnd, LPARAM lParam) {
    CloseEnumCtx *ctx = (CloseEnumCtx *)lParam;
    DWORD wpid = 0;
    GetWindowThreadProcessId(hwnd, &wpid);
    if (wpid == ctx->pid) {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    return TRUE;
}

static BOOL PathMatchesAny(LPCWSTR imagePath, LPCWSTR exe1, LPCWSTR exe2, LPCWSTR exe3) {
    if (exe1 && exe1[0] &&
        CompareStringOrdinal(imagePath, -1, exe1, -1, TRUE) == CSTR_EQUAL) {
        return TRUE;
    }
    if (exe2 && exe2[0] &&
        CompareStringOrdinal(imagePath, -1, exe2, -1, TRUE) == CSTR_EQUAL) {
        return TRUE;
    }
    if (exe3 && exe3[0] &&
        CompareStringOrdinal(imagePath, -1, exe3, -1, TRUE) == CSTR_EQUAL) {
        return TRUE;
    }
    return FALSE;
}

static BOOL EndsWithIgnoreCase(LPCWSTR text, LPCWSTR suffix) {
    if (!text || !suffix) {
        return FALSE;
    }
    size_t textLen = wcslen(text);
    size_t suffixLen = wcslen(suffix);
    if (textLen < suffixLen) {
        return FALSE;
    }
    return CompareStringOrdinal(text + (textLen - suffixLen), -1, suffix, -1, TRUE) == CSTR_EQUAL;
}

static BOOL SameParentDirectory(LPCWSTR left, LPCWSTR right) {
    if (!left || !right || !left[0] || !right[0]) {
        return FALSE;
    }
    WCHAR leftFull[UPDATER_PATH_CAP];
    WCHAR rightFull[UPDATER_PATH_CAP];
    LPWSTR leftFile = NULL;
    LPWSTR rightFile = NULL;
    DWORD leftLen = GetFullPathNameW(left, UPDATER_PATH_CAP, leftFull, &leftFile);
    DWORD rightLen = GetFullPathNameW(right, UPDATER_PATH_CAP, rightFull, &rightFile);
    if (leftLen == 0 || leftLen >= UPDATER_PATH_CAP ||
        rightLen == 0 || rightLen >= UPDATER_PATH_CAP ||
        !leftFile || !rightFile ||
        leftFile <= leftFull || rightFile <= rightFull ||
        !leftFile[0] || !rightFile[0] ||
        wcschr(leftFile, L':') != NULL || wcschr(rightFile, L':') != NULL) {
        return FALSE;
    }
    size_t leftDirLen = (size_t)(leftFile - leftFull);
    size_t rightDirLen = (size_t)(rightFile - rightFull);
    if (leftDirLen != rightDirLen) {
        return FALSE;
    }
    if (CompareStringOrdinal(leftFull, (int)leftDirLen, rightFull, (int)rightDirLen, TRUE) != CSTR_EQUAL) {
        return FALSE;
    }
    // Companion Settings destination must be a distinct file in the dock's parent directory.
    if (CompareStringOrdinal(leftFull, -1, rightFull, -1, TRUE) == CSTR_EQUAL) {
        return FALSE;
    }
    return TRUE;
}

static BOOL BuildSiblingPath(LPCWSTR referencePath, LPCWSTR fileName, WCHAR out[UPDATER_PATH_CAP]) {
    if (!referencePath || !fileName) {
        return FALSE;
    }
    const WCHAR *lastSlash = wcsrchr(referencePath, L'\\');
    if (!lastSlash) {
        return FALSE;
    }
    size_t prefixLen = (size_t)(lastSlash - referencePath + 1);
    size_t nameLen = wcslen(fileName);
    if (prefixLen + nameLen >= UPDATER_PATH_CAP) {
        return FALSE;
    }
    wmemcpy(out, referencePath, prefixLen);
    wmemcpy(out + prefixLen, fileName, nameLen + 1);
    return TRUE;
}

static BOOL CloseAndWaitPid(DWORD pid, LPCWSTR exe1, LPCWSTR exe2, LPCWSTR exe3) {
    if (pid == 0) {
        return TRUE;
    }
    HANDLE hProc = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!hProc) {
        return GetLastError() == ERROR_INVALID_PARAMETER;
    }
    WCHAR imagePath[UPDATER_PATH_CAP];
    DWORD len = UPDATER_PATH_CAP;
    DWORD wait = WaitForSingleObject(hProc, 0);
    if (wait == WAIT_TIMEOUT &&
        QueryFullProcessImageNameW(hProc, 0, imagePath, &len) &&
        PathMatchesAny(imagePath, exe1, exe2, exe3)) {
        CloseEnumCtx ctx = {pid};
        EnumWindows(ClosePidWindowsProc, (LPARAM)&ctx);
        wait = WaitForSingleObject(hProc, GRACEFUL_WAIT_MS);
    } else if (wait == WAIT_TIMEOUT) {
        // A Settings process can exit before the image query completes.
        wait = WaitForSingleObject(hProc, 0);
    }
    CloseHandle(hProc);
    return wait == WAIT_OBJECT_0;
}

static int HexDigit(WCHAR digit) {
    if (digit >= L'0' && digit <= L'9') return digit - L'0';
    if (digit >= L'a' && digit <= L'f') return digit - L'a' + 10;
    if (digit >= L'A' && digit <= L'F') return digit - L'A' + 10;
    return -1;
}

static BOOL ParseDigest(LPCWSTR text, BYTE digest[SHA256_SIZE]) {
    if (!text || wcslen(text) != 2 * SHA256_SIZE) {
        return FALSE;
    }
    for (size_t i = 0; i < SHA256_SIZE; ++i) {
        int high = HexDigit(text[2 * i]);
        int low = HexDigit(text[2 * i + 1]);
        if (high < 0 || low < 0) {
            return FALSE;
        }
        digest[i] = (BYTE)((high << 4) | low);
    }
    return TRUE;
}

// Verify the exact bytes installed, including across the elevation boundary.
// The new file inherits the installation directory's security descriptor.
static BOOL StagePayload(HANDLE source, HANDLE output, const BYTE expected[SHA256_SIZE]) {
    LARGE_INTEGER len;
    if (!GetFileSizeEx(source, &len) || len.QuadPart < 2 || len.QuadPart > MAX_PAYLOAD_SIZE) {
        return FALSE;
    }
    BCRYPT_ALG_HANDLE algorithm = NULL;
    BCRYPT_HASH_HANDLE hash = NULL;
    BOOL ok = FALSE;
    if (BCryptOpenAlgorithmProvider(&algorithm, BCRYPT_SHA256_ALGORITHM, NULL, 0) < 0 ||
        BCryptCreateHash(algorithm, &hash, NULL, 0, NULL, 0, 0) < 0) {
        goto cleanup;
    }

    BYTE buffer[64 * 1024];
    BYTE digest[SHA256_SIZE];
    LONGLONG remaining = len.QuadPart;
    while (remaining > 0) {
        DWORD count = remaining > (LONGLONG)sizeof(buffer) ? sizeof(buffer) : (DWORD)remaining;
        DWORD read = 0, written = 0;
        if (!ReadFile(source, buffer, count, &read, NULL) || read != count ||
            (remaining == len.QuadPart && (buffer[0] != 'M' || buffer[1] != 'Z')) ||
            BCryptHashData(hash, buffer, read, 0) < 0 ||
            !WriteFile(output, buffer, read, &written, NULL) || written != read) {
            goto cleanup;
        }
        remaining -= read;
    }
    if (BCryptFinishHash(hash, digest, sizeof(digest), 0) >= 0 &&
        memcmp(digest, expected, sizeof(digest)) == 0) {
        // Ask Windows to validate the image before closing any app windows.
        HANDLE image = CreateFileMappingW(source, NULL, PAGE_READONLY | SEC_IMAGE_NO_EXECUTE, 0, 0, NULL);
        if (image) {
            CloseHandle(image);
            ok = FlushFileBuffers(output);
        }
    }

cleanup:
    if (hash) BCryptDestroyHash(hash);
    if (algorithm) BCryptCloseAlgorithmProvider(algorithm, 0);
    return ok;
}

static BOOL SwapFileWithBackup(
    LPCWSTR dstPath,
    LPCWSTR newPath,
    LPCWSTR bakPath,
    BOOL allowCreate,
    BOOL *usedBackup,
    BOOL *rollbackFailed
) {
    *usedBackup = FALSE;
    *rollbackFailed = FALSE;
    for (int attempt = 0; attempt < SWAP_RETRIES; attempt++) {
        if (ReplaceFileW(dstPath, newPath, bakPath, 0, NULL, NULL)) {
            *usedBackup = TRUE;
            return TRUE;
        }
        DWORD error = GetLastError();
        if (allowCreate && (error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND)) {
            if (MoveFileExW(newPath, dstPath, MOVEFILE_WRITE_THROUGH)) {
                return TRUE;
            }
            error = GetLastError();
        }
        if (error == ERROR_UNABLE_TO_MOVE_REPLACEMENT_2) {
            // ReplaceFile can move the original to the backup before reporting failure.
            if (!MoveFileExW(bakPath, dstPath, MOVEFILE_WRITE_THROUGH)) {
                *rollbackFailed = TRUE;
            }
            return FALSE;
        }
        if (error != ERROR_SHARING_VIOLATION && error != ERROR_LOCK_VIOLATION &&
            error != ERROR_ACCESS_DENIED && error != ERROR_USER_MAPPED_FILE) {
            return FALSE;
        }
        Sleep(SWAP_SLEEP_MS);
    }
    return FALSE;
}

static BOOL LaunchExecutable(LPCWSTR exePath) {
    WCHAR dir[UPDATER_PATH_CAP];
    if (wcsncpy_s(dir, UPDATER_PATH_CAP, exePath, _TRUNCATE) != 0) {
        return FALSE;
    }
    WCHAR *lastSlash = wcsrchr(dir, L'\\');
    if (lastSlash && lastSlash[1]) {
        lastSlash[1] = L'\0';
    }
    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    ZeroMemory(&si, sizeof(si));
    ZeroMemory(&pi, sizeof(pi));
    si.cb = sizeof(si);
    BOOL ok = CreateProcessW(
        exePath,
        NULL,
        NULL,
        NULL,
        FALSE,
        DETACHED_PROCESS | CREATE_DEFAULT_ERROR_MODE,
        NULL,
        lastSlash ? dir : NULL,
        &si,
        &pi
    );
    if (ok) {
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    return ok;
}

int WINAPI wWinMain(HINSTANCE hInstance, HINSTANCE hPrevInstance, LPWSTR lpCmdLine, int nCmdShow) {
    (void)hInstance;
    (void)hPrevInstance;
    (void)lpCmdLine;
    (void)nCmdShow;
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX);

    int argc = 0;
    LPWSTR *argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    if (!argv) {
        return 1;
    }

    DWORD dockPid = 0;
    DWORD settingsPid = 0;
    LPCWSTR srcPath = NULL;
    LPCWSTR dstPath = NULL;
    LPCWSTR sha256 = NULL;
    LPCWSTR settingsSrcPath = NULL;
    LPCWSTR settingsDstPath = NULL;
    LPCWSTR settingsSha256 = NULL;

    for (int i = 1; i < argc; i++) {
        if (wcsncmp(argv[i], L"--pid=", 6) == 0) {
            dockPid = (DWORD)wcstoul(argv[i] + 6, NULL, 10);
        } else if (wcsncmp(argv[i], L"--settings-pid=", 15) == 0) {
            settingsPid = (DWORD)wcstoul(argv[i] + 15, NULL, 10);
        } else if (wcsncmp(argv[i], L"--src=", 6) == 0) {
            srcPath = argv[i] + 6;
        } else if (wcsncmp(argv[i], L"--dst=", 6) == 0) {
            dstPath = argv[i] + 6;
        } else if (wcsncmp(argv[i], L"--sha256=", 9) == 0) {
            sha256 = argv[i] + 9;
        } else if (wcsncmp(argv[i], L"--settings-src=", 15) == 0) {
            settingsSrcPath = argv[i] + 15;
        } else if (wcsncmp(argv[i], L"--settings-dst=", 15) == 0) {
            settingsDstPath = argv[i] + 15;
        } else if (wcsncmp(argv[i], L"--settings-sha256=", 18) == 0) {
            settingsSha256 = argv[i] + 18;
        }
    }

    BYTE expected[SHA256_SIZE];
    BYTE settingsExpected[SHA256_SIZE];
    BOOL hasSettingsUpdate = (settingsSrcPath != NULL || settingsDstPath != NULL || settingsSha256 != NULL);
    if (!srcPath || !dstPath || !srcPath[0] || !dstPath[0] || !ParseDigest(sha256, expected)) {
        LocalFree(argv);
        return 2;
    }
    if (hasSettingsUpdate &&
        (!settingsSrcPath || !settingsDstPath || !settingsSrcPath[0] || !settingsDstPath[0] ||
         !ParseDigest(settingsSha256, settingsExpected) ||
         !SameParentDirectory(dstPath, settingsDstPath))) {
        LocalFree(argv);
        return 2;
    }

    WCHAR bakPath[UPDATER_PATH_CAP], newPath[UPDATER_PATH_CAP], lockPath[UPDATER_PATH_CAP];
    WCHAR settingsBakPath[UPDATER_PATH_CAP], settingsNewPath[UPDATER_PATH_CAP];
    WCHAR defaultSettingsExe[UPDATER_PATH_CAP];
    WCHAR archSettingsExe[UPDATER_PATH_CAP];
    defaultSettingsExe[0] = L'\0';
    archSettingsExe[0] = L'\0';
    unsigned long pid = GetCurrentProcessId();
    if (_snwprintf_s(bakPath, UPDATER_PATH_CAP, _TRUNCATE, L"%ls.bak.%lu", dstPath, pid) < 0 ||
        _snwprintf_s(newPath, UPDATER_PATH_CAP, _TRUNCATE, L"%ls.new.%lu", dstPath, pid) < 0 ||
        _snwprintf_s(lockPath, UPDATER_PATH_CAP, _TRUNCATE, L"%ls.update-lock", dstPath) < 0) {
        LocalFree(argv);
        return 4;
    }
    if (hasSettingsUpdate &&
        (_snwprintf_s(settingsBakPath, UPDATER_PATH_CAP, _TRUNCATE, L"%ls.bak.%lu", settingsDstPath, pid) < 0 ||
         _snwprintf_s(settingsNewPath, UPDATER_PATH_CAP, _TRUNCATE, L"%ls.new.%lu", settingsDstPath, pid) < 0)) {
        LocalFree(argv);
        return 4;
    }
    BuildSiblingPath(dstPath, L"OpenTaskBarSettings.exe", defaultSettingsExe);
    if (EndsWithIgnoreCase(dstPath, L"-x64.exe")) {
        BuildSiblingPath(dstPath, L"OpenTaskbarSettings-x64.exe", archSettingsExe);
    } else if (EndsWithIgnoreCase(dstPath, L"-x86.exe")) {
        BuildSiblingPath(dstPath, L"OpenTaskbarSettings-x86.exe", archSettingsExe);
    }

    // Serialize all updaters for this destination, including Settings and the watcher.
    HANDLE lock = CreateFileW(lockPath, GENERIC_WRITE, 0, NULL, CREATE_NEW,
        FILE_ATTRIBUTE_NORMAL | FILE_FLAG_DELETE_ON_CLOSE, NULL);
    if (lock == INVALID_HANDLE_VALUE) {
        LocalFree(argv);
        return 4;
    }

    int result = 3;
    BOOL staged = FALSE;
    BOOL settingsStaged = FALSE;
    HANDLE source = INVALID_HANDLE_VALUE;
    HANDLE settingsSource = INVALID_HANDLE_VALUE;

    source = CreateFileW(srcPath, GENERIC_READ | DELETE, FILE_SHARE_READ, NULL,
        OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, NULL);
    if (source == INVALID_HANDLE_VALUE) {
        goto cleanup;
    }
    // Preserve any recovery backup left by a previous failed transaction.
    if (GetFileAttributesW(bakPath) != INVALID_FILE_ATTRIBUTES || GetLastError() != ERROR_FILE_NOT_FOUND) {
        result = 4;
        goto cleanup;
    }
    HANDLE output = CreateFileW(newPath, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, NULL);
    if (output == INVALID_HANDLE_VALUE) {
        goto cleanup;
    }
    staged = TRUE;
    BOOL verified = StagePayload(source, output, expected);
    CloseHandle(output);
    if (!verified) {
        goto cleanup;
    }

    if (hasSettingsUpdate) {
        settingsSource = CreateFileW(settingsSrcPath, GENERIC_READ | DELETE, FILE_SHARE_READ, NULL,
            OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, NULL);
        if (settingsSource == INVALID_HANDLE_VALUE) {
            goto cleanup;
        }
        if (GetFileAttributesW(settingsBakPath) != INVALID_FILE_ATTRIBUTES ||
            GetLastError() != ERROR_FILE_NOT_FOUND) {
            result = 4;
            goto cleanup;
        }
        HANDLE settingsOutput = CreateFileW(settingsNewPath, GENERIC_WRITE, 0, NULL, CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL, NULL);
        if (settingsOutput == INVALID_HANDLE_VALUE) {
            goto cleanup;
        }
        settingsStaged = TRUE;
        BOOL settingsVerified = StagePayload(settingsSource, settingsOutput, settingsExpected);
        CloseHandle(settingsOutput);
        if (!settingsVerified) {
            goto cleanup;
        }
    }

    // Give both Settings (OpenTaskBarSettings.exe or legacy OpenTaskBar.exe) and the dock
    // a chance to exit cleanly and signal the watchdog before swapping executables.
    LPCWSTR settingsMatch = hasSettingsUpdate ? settingsDstPath : defaultSettingsExe;
    LPCWSTR settingsArchMatch = hasSettingsUpdate ? NULL : archSettingsExe;
    if (!CloseAndWaitPid(settingsPid, settingsMatch, dstPath, settingsArchMatch) ||
        (dockPid != 0 && !CloseAndWaitPid(dockPid, dstPath, NULL, NULL))) {
        result = 7;
        goto cleanup;
    }

    result = 5;
    BOOL dockUsedBak = FALSE;
    BOOL dockRollbackFailed = FALSE;
    if (SwapFileWithBackup(dstPath, newPath, bakPath, FALSE, &dockUsedBak, &dockRollbackFailed)) {
        staged = FALSE;
        BOOL settingsOk = TRUE;
        BOOL settingsUsedBak = FALSE;
        BOOL settingsRollbackFailed = FALSE;
        if (hasSettingsUpdate) {
            settingsOk = SwapFileWithBackup(
                settingsDstPath,
                settingsNewPath,
                settingsBakPath,
                TRUE,
                &settingsUsedBak,
                &settingsRollbackFailed
            );
            if (settingsOk) {
                settingsStaged = FALSE;
            }
        }
        if (settingsOk && LaunchExecutable(dstPath)) {
            if (dockUsedBak) DeleteFileW(bakPath);
            if (settingsUsedBak) DeleteFileW(settingsBakPath);
            result = 0;
            goto cleanup;
        }
        result = settingsOk ? 6 : 5;
        if (settingsUsedBak) {
            if (!MoveFileExW(settingsBakPath, settingsDstPath, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
                settingsRollbackFailed = TRUE;
            }
        } else if (hasSettingsUpdate && !settingsStaged) {
            DeleteFileW(settingsDstPath);
        }
        if (dockUsedBak &&
            !MoveFileExW(bakPath, dstPath, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
            result = 8;
            goto cleanup;
        }
        if (settingsRollbackFailed) {
            result = 8;
            goto cleanup;
        }
    } else if (dockRollbackFailed) {
        result = 8;
        goto cleanup;
    }
    LaunchExecutable(dstPath);

cleanup:
    if (staged) {
        DeleteFileW(newPath);
    }
    if (settingsStaged) {
        DeleteFileW(settingsNewPath);
    }
    if (settingsSource != INVALID_HANDLE_VALUE) {
        if (result == 0) {
            FILE_DISPOSITION_INFO disposition = {TRUE};
            SetFileInformationByHandle(settingsSource, FileDispositionInfo, &disposition, sizeof(disposition));
        }
        CloseHandle(settingsSource);
    }
    if (source != INVALID_HANDLE_VALUE) {
        if (result == 0) {
            FILE_DISPOSITION_INFO disposition = {TRUE};
            SetFileInformationByHandle(source, FileDispositionInfo, &disposition, sizeof(disposition));
        }
        CloseHandle(source);
    }
    CloseHandle(lock);
    LocalFree(argv);
    return result;
}
