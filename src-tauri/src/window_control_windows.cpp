// Only the selected, human-approved native window is accessible to this adapter.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <objbase.h>
#include <oleauto.h>
#include <commctrl.h>
#include <dwmapi.h>
#include <UIAutomation.h>
#include <wrl/client.h>
#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <cwchar>
#include <cwctype>
#include <memory>
#include <string>
#include <utility>
#include <vector>

using Microsoft::WRL::ComPtr;

namespace {
enum Operation { ObserveWindow, PressControl, TypeIntoControl };
constexpr size_t max_windows = 30;
constexpr size_t max_nodes = 250;
constexpr size_t max_controls = 60;
using Clock = std::chrono::steady_clock;

struct Handle {
    HANDLE value = nullptr;
    explicit Handle(HANDLE handle = nullptr) : value(handle) {}
    ~Handle() { if (value) CloseHandle(value); }
    Handle(const Handle&) = delete;
    Handle& operator=(const Handle&) = delete;
};

struct Apartment {
    HRESULT result = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    ~Apartment() { if (SUCCEEDED(result)) CoUninitialize(); }
};

struct AutoString {
    BSTR value = nullptr;
    ~AutoString() { SysFreeString(value); }
    AutoString(const AutoString&) = delete;
    AutoString& operator=(const AutoString&) = delete;
    AutoString() = default;
    bool empty() const { return !value || SysStringLen(value) == 0; }
    std::wstring text() const {
        return value && SysStringLen(value) <= 320 ? std::wstring(value, SysStringLen(value)) : L"";
    }
};

std::wstring from_utf8(const char* text) {
    if (!text) return L"";
    int length = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text, -1, nullptr, 0);
    if (length <= 0) return L"";
    std::wstring result(static_cast<size_t>(length), L'\0');
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text, -1, result.data(), length) != length)
        return L"";
    result.resize(static_cast<size_t>(length - 1));
    return result;
}

std::string to_utf8(const std::wstring& text) {
    if (text.empty()) return "";
    int count = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text.data(),
        static_cast<int>(text.size()), nullptr, 0, nullptr, nullptr);
    if (count <= 0) return "";
    std::string result(static_cast<size_t>(count), '\0');
    if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text.data(),
        static_cast<int>(text.size()), result.data(), count, nullptr, nullptr)) return "";
    return result;
}

char* reply(const std::string& text) {
    auto* result = static_cast<char*>(std::malloc(text.size() + 1));
    if (result) std::memcpy(result, text.c_str(), text.size() + 1);
    return result;
}

std::wstring bounded_name(std::wstring name) {
    if (name.size() > 320) return L"";
    while (!name.empty() && std::iswspace(name.front())) name.erase(name.begin());
    while (!name.empty() && std::iswspace(name.back())) name.pop_back();
    if (name.empty() || name.size() > 160 ||
        std::any_of(name.begin(), name.end(), [](wchar_t ch) {
            return std::iswcntrl(ch) != 0 || ch == 0x061c || ch == 0x200e || ch == 0x200f ||
                (ch >= 0x202a && ch <= 0x202e) || (ch >= 0x2066 && ch <= 0x2069);
        }) ||
        to_utf8(name).empty()) return L"";
    return name;
}

std::wstring basename(const std::wstring& path) {
    size_t slash = path.find_last_of(L"\\/");
    return slash == std::wstring::npos ? path : path.substr(slash + 1);
}

std::wstring process_image(HANDLE process) {
    std::wstring path(32768, L'\0');
    DWORD size = static_cast<DWORD>(path.size());
    if (!QueryFullProcessImageNameW(process, 0, path.data(), &size)) return L"";
    path.resize(size);
    return path;
}

bool token_data(HANDLE token, TOKEN_INFORMATION_CLASS type, std::vector<BYTE>& data) {
    DWORD size = 0;
    GetTokenInformation(token, type, nullptr, 0, &size);
    if (size == 0 || size > 65536) return false;
    data.resize(size);
    return GetTokenInformation(token, type, data.data(), size, &size) != FALSE;
}

bool same_user_and_ordinary_integrity(HANDLE process) {
    HANDLE target_raw = nullptr, ours_raw = nullptr;
    if (!OpenProcessToken(process, TOKEN_QUERY, &target_raw)) return false;
    Handle target(target_raw);
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &ours_raw)) return false;
    Handle ours(ours_raw);
    std::vector<BYTE> target_user, our_user, integrity;
    if (!token_data(target.value, TokenUser, target_user) ||
        !token_data(ours.value, TokenUser, our_user) ||
        !token_data(target.value, TokenIntegrityLevel, integrity)) return false;
    auto* other = reinterpret_cast<TOKEN_USER*>(target_user.data());
    auto* self = reinterpret_cast<TOKEN_USER*>(our_user.data());
    auto* level = reinterpret_cast<TOKEN_MANDATORY_LABEL*>(integrity.data());
    if (!IsValidSid(other->User.Sid) || !IsValidSid(self->User.Sid) ||
        !EqualSid(other->User.Sid, self->User.Sid) || !IsValidSid(level->Label.Sid)) return false;
    BYTE count = *GetSidSubAuthorityCount(level->Label.Sid);
    return count && *GetSidSubAuthority(level->Label.Sid, count - 1) <= SECURITY_MANDATORY_MEDIUM_RID;
}

std::wstring desktop_name(HDESK desktop) {
    wchar_t name[256]{};
    if (!desktop || !GetUserObjectInformationW(desktop, UOI_NAME, name, static_cast<DWORD>(sizeof(name)), nullptr))
        return L"";
    return name;
}

bool on_input_desktop() {
    HDESK input = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    if (!input) return false;
    std::wstring active = desktop_name(input);
    CloseDesktop(input);
    return !active.empty() && active == desktop_name(GetThreadDesktop(GetCurrentThreadId()));
}

struct WindowIdentity {
    HWND window = nullptr;
    DWORD pid = 0;
    DWORD thread = 0;
    uint64_t created = 0;
    std::wstring image;
    std::wstring title;
    std::wstring class_name;
};

bool snapshot(HWND window, WindowIdentity& result) {
    if (!IsWindow(window) || !IsWindowVisible(window) || IsIconic(window) ||
        GetAncestor(window, GA_ROOT) != window || GetWindow(window, GW_OWNER) ||
        (GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOOLWINDOW)) return false;
    DWORD cloaked = 0;
    if (FAILED(DwmGetWindowAttribute(window, DWMWA_CLOAKED, &cloaked, static_cast<DWORD>(sizeof(cloaked)))) || cloaked)
        return false;
    DWORD pid = 0, session = 0, current_session = 0;
    DWORD thread = GetWindowThreadProcessId(window, &pid);
    if (!thread || !pid || pid == GetCurrentProcessId() ||
        !ProcessIdToSessionId(pid, &session) || !ProcessIdToSessionId(GetCurrentProcessId(), &current_session) ||
        !session || session != current_session) return false;
    int length = GetWindowTextLengthW(window);
    if (length <= 0 || length > 160) return false;
    wchar_t title[162]{}, class_name[256]{};
    if (GetWindowTextW(window, title, 162) != length ||
        !GetClassNameW(window, class_name, 256)) return false;
    std::wstring clean = bounded_name(title);
    if (clean.empty() || !wcscmp(class_name, L"Shell_TrayWnd") ||
        !wcscmp(class_name, L"Progman") || !wcscmp(class_name, L"WorkerW")) return false;
    Handle process(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, pid));
    if (!process.value || WaitForSingleObject(process.value, 0) != WAIT_TIMEOUT ||
        !same_user_and_ordinary_integrity(process.value)) return false;
    std::wstring image = process_image(process.value);
    if (image.empty() || !_wcsicmp(basename(image).c_str(), L"consilium.exe") ||
        !_wcsicmp(image.c_str(), process_image(GetCurrentProcess()).c_str())) return false;
    FILETIME creation{}, exit{}, kernel{}, user{};
    if (!GetProcessTimes(process.value, &creation, &exit, &kernel, &user)) return false;
    DWORD current_pid = 0;
    if (GetWindowThreadProcessId(window, &current_pid) != thread || current_pid != pid ||
        WaitForSingleObject(process.value, 0) != WAIT_TIMEOUT) return false;
    result = {window, pid, thread,
        (static_cast<uint64_t>(creation.dwHighDateTime) << 32) | creation.dwLowDateTime,
        std::move(image), std::move(clean), class_name};
    return true;
}

bool unchanged(const WindowIdentity& selected) {
    WindowIdentity now;
    return on_input_desktop() && snapshot(selected.window, now) &&
        now.pid == selected.pid && now.thread == selected.thread && now.created == selected.created &&
        !_wcsicmp(now.image.c_str(), selected.image.c_str()) &&
        now.title == selected.title && now.class_name == selected.class_name;
}

struct WindowList {
    std::vector<WindowIdentity> items;
    Clock::time_point deadline = Clock::now() + std::chrono::seconds(2);
    bool complete = true;
};

BOOL CALLBACK collect_window(HWND window, LPARAM context) noexcept {
    auto* list = reinterpret_cast<WindowList*>(context);
    try {
        if (Clock::now() >= list->deadline) { list->complete = false; return FALSE; }
        WindowIdentity item;
        if (snapshot(window, item)) {
            if (list->items.size() >= max_windows) { list->complete = false; return FALSE; }
            list->items.push_back(std::move(item));
        }
        return TRUE;
    } catch (...) { list->complete = false; return FALSE; }
}

std::wstring dialog_label(const WindowIdentity& window) {
    return basename(window.image) + L" - " + window.title + L" (PID " +
        std::to_wstring(window.pid) + L")";
}

std::wstring escaped_label(const std::wstring& label) {
    std::wstring result;
    for (wchar_t ch : label) { result.push_back(ch); if (ch == L'&') result.push_back(ch); }
    return result;
}

struct ApprovedRequest {
    WindowIdentity target;
    Operation operation;
    std::wstring requester, reason, control, text;
    std::vector<int> root_id, control_id;
    bool prepared = false;
    bool approved = false;
    bool consumed = false;
};

std::wstring description(const ApprovedRequest& request) {
    switch (request.operation) {
        case ObserveWindow: return L"Read the selected window title and accessible control names and supported actions into the conversation.";
        case PressControl: return L"Press the exact accessible control: " + request.control;
        case TypeIntoControl: return L"Enter this text into the empty, non-password edit named " +
            request.control + L":\n" + request.text;
    }
    return L"";
}

bool owner_ready(HWND owner) {
    DWORD pid = 0;
    return on_input_desktop() && IsWindow(owner) && IsWindowVisible(owner) &&
        GetWindowThreadProcessId(owner, &pid) && pid == GetCurrentProcessId() &&
        GetForegroundWindow() == owner;
}

bool select_window(HWND owner, const ApprovedRequest& request, WindowList& choices, size_t& selected) {
    std::vector<std::wstring> names;
    std::vector<TASKDIALOG_BUTTON> radios;
    for (const auto& window : choices.items) names.push_back(escaped_label(dialog_label(window)));
    for (size_t i = 0; i < names.size(); ++i)
        radios.push_back({static_cast<int>(i + 100), names[i].c_str()});
    std::wstring header = request.requester + L" requests window control";
    std::wstring detail = description(request) + L"\n\nReason: " + request.reason +
        L"\n\nSelect a window to review. No action runs at this step.";
    TASKDIALOG_BUTTON next{IDOK, L"Review selected window"};
    TASKDIALOGCONFIG dialog{};
    dialog.cbSize = static_cast<UINT>(sizeof(dialog));
    dialog.hwndParent = owner;
    dialog.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_NO_DEFAULT_RADIO_BUTTON | TDF_POSITION_RELATIVE_TO_WINDOW;
    dialog.dwCommonButtons = TDCBF_CANCEL_BUTTON;
    dialog.pszWindowTitle = L"Consilium window control";
    dialog.pszMainInstruction = header.c_str();
    dialog.pszContent = detail.c_str();
    dialog.cButtons = 1;
    dialog.pButtons = &next;
    dialog.nDefaultButton = IDCANCEL;
    dialog.cRadioButtons = static_cast<UINT>(radios.size());
    dialog.pRadioButtons = radios.data();
    int button = 0, radio = 0;
    if (FAILED(TaskDialogIndirect(&dialog, &button, &radio, nullptr)) ||
        button != IDOK || radio < 100 || static_cast<size_t>(radio - 100) >= choices.items.size()) return false;
    selected = static_cast<size_t>(radio - 100);
    return true;
}

bool confirm_window(HWND owner, const ApprovedRequest& request) {
    std::wstring header = request.requester + L" requests one window action";
    std::wstring detail = L"Selected window: " + dialog_label(request.target) + L"\n\n" +
        description(request) + L"\n\nReason: " + request.reason;
    TASKDIALOG_BUTTON allow{IDOK, L"Allow once"};
    TASKDIALOGCONFIG dialog{};
    dialog.cbSize = static_cast<UINT>(sizeof(dialog));
    dialog.hwndParent = owner;
    dialog.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
    dialog.dwCommonButtons = TDCBF_CANCEL_BUTTON;
    dialog.pszWindowTitle = L"Consilium window control";
    dialog.pszMainInstruction = header.c_str();
    dialog.pszContent = detail.c_str();
    dialog.cButtons = 1;
    dialog.pButtons = &allow;
    dialog.nDefaultButton = IDCANCEL;
    int button = 0;
    return SUCCEEDED(TaskDialogIndirect(&dialog, &button, nullptr, nullptr)) && button == IDOK;
}

bool runtime_id(IUIAutomationElement* element, std::vector<int>& id) {
    struct Array {
        SAFEARRAY* value = nullptr;
        ~Array() { if (value) SafeArrayDestroy(value); }
    } array;
    if (FAILED(element->GetRuntimeId(&array.value)) || !array.value) return false;
    LONG lower = 0, upper = -1;
    VARTYPE type = VT_EMPTY;
    bool valid = SUCCEEDED(SafeArrayGetVartype(array.value, &type)) && type == VT_I4 &&
        SafeArrayGetDim(array.value) == 1 && SafeArrayGetElemsize(array.value) == sizeof(int) &&
        SUCCEEDED(SafeArrayGetLBound(array.value, 1, &lower)) && SUCCEEDED(SafeArrayGetUBound(array.value, 1, &upper)) &&
        upper >= lower && static_cast<int64_t>(upper) - lower < 64;
    if (!valid) return false;
    id.clear();
    for (int64_t position = lower; position <= upper; ++position) {
        LONG index = static_cast<LONG>(position);
        int value = 0;
        if (FAILED(SafeArrayGetElement(array.value, &index, &value))) return false;
        id.push_back(value);
    }
    return true;
}

bool automation(ComPtr<IUIAutomation>& uia) {
    if (FAILED(CoCreateInstance(__uuidof(CUIAutomation8), nullptr, CLSCTX_INPROC_SERVER,
        IID_PPV_ARGS(&uia)))) return false;
    ComPtr<IUIAutomation2> options;
    return SUCCEEDED(uia.As(&options)) && SUCCEEDED(options->put_ConnectionTimeout(250)) &&
        SUCCEEDED(options->put_TransactionTimeout(250)) && SUCCEEDED(options->put_AutoSetFocus(FALSE));
}

bool root_for(IUIAutomation* uia, const WindowIdentity& target, ComPtr<IUIAutomationElement>& root,
              std::vector<int>& id) {
    if (FAILED(uia->ElementFromHandle(target.window, &root)) || !root) return false;
    int pid = 0;
    UIA_HWND hwnd = nullptr;
    return SUCCEEDED(root->get_CurrentProcessId(&pid)) && pid > 0 &&
        static_cast<DWORD>(pid) == target.pid &&
        SUCCEEDED(root->get_CurrentNativeWindowHandle(&hwnd)) && hwnd == target.window &&
        runtime_id(root.Get(), id);
}

bool same_element(IUIAutomation* uia, IUIAutomationElement* left, IUIAutomationElement* right) {
    BOOL equal = FALSE;
    return SUCCEEDED(uia->CompareElements(left, right, &equal)) && equal;
}

bool excluded_type(CONTROLTYPEID type) {
    return type == UIA_WindowControlTypeId || type == UIA_MenuControlTypeId ||
        type == UIA_MenuBarControlTypeId || type == UIA_ToolTipControlTypeId;
}

bool within_window(IUIAutomation* uia, IUIAutomationTreeWalker* walker,
                   IUIAutomationElement* root, IUIAutomationElement* element, DWORD wanted_pid,
                   Clock::time_point deadline) {
    ComPtr<IUIAutomationElement> current = element;
    for (size_t depth = 0; depth < 24; ++depth) {
        if (Clock::now() >= deadline) return false;
        int pid = 0;
        if (FAILED(current->get_CurrentProcessId(&pid)) || pid <= 0 ||
            static_cast<DWORD>(pid) != wanted_pid) return false;
        if (same_element(uia, current.Get(), root)) return Clock::now() < deadline;
        CONTROLTYPEID type = 0;
        BOOL password = FALSE, enabled = FALSE, offscreen = TRUE;
        if (FAILED(current->get_CurrentControlType(&type)) || excluded_type(type) ||
            FAILED(current->get_CurrentIsPassword(&password)) || password ||
            FAILED(current->get_CurrentIsEnabled(&enabled)) || !enabled ||
            FAILED(current->get_CurrentIsOffscreen(&offscreen)) || offscreen ||
            Clock::now() >= deadline) return false;
        ComPtr<IUIAutomationElement> parent;
        if (FAILED(walker->GetParentElement(current.Get(), &parent)) || !parent) return false;
        current = std::move(parent);
    }
    return false;
}

struct Capabilities {
    std::wstring name;
    ComPtr<IUIAutomationInvokePattern> invoke;
    ComPtr<IUIAutomationValuePattern> value;
    bool children = true;
};

bool pattern_available(IUIAutomationElement* element, PROPERTYID property, bool& available) {
    VARIANT value;
    VariantInit(&value);
    HRESULT status = element->GetCurrentPropertyValue(property, &value);
    bool valid = SUCCEEDED(status) && value.vt == VT_BOOL;
    available = valid && value.boolVal == VARIANT_TRUE;
    VariantClear(&value);
    return valid;
}

bool describe(IUIAutomationElement* element, const ApprovedRequest& request, Capabilities& result) {
    int pid = 0;
    CONTROLTYPEID type = 0;
    BOOL password = FALSE, enabled = FALSE, offscreen = TRUE;
    if (FAILED(element->get_CurrentProcessId(&pid)) || FAILED(element->get_CurrentControlType(&type)) ||
        FAILED(element->get_CurrentIsPassword(&password))) return false;
    if (pid <= 0 || static_cast<DWORD>(pid) != request.target.pid || password || excluded_type(type)) {
        result.children = false;
        return true;
    }
    if (FAILED(element->get_CurrentIsEnabled(&enabled)) || FAILED(element->get_CurrentIsOffscreen(&offscreen)))
        return false;
    if (!enabled || offscreen) { result.children = false; return true; }
    AutoString name;
    if (FAILED(element->get_CurrentName(&name.value))) return false;
    result.name = bounded_name(name.text());
    if (result.name.empty() || (request.operation != ObserveWindow && result.name != request.control)) return true;
    // No pointer or keyboard fallback, and no action from a different provider process.
    if (request.operation != TypeIntoControl) {
        bool available = false;
        if (!pattern_available(element, UIA_IsInvokePatternAvailablePropertyId, available)) return false;
        if (available && (FAILED(element->GetCurrentPatternAs(UIA_InvokePatternId, IID_PPV_ARGS(&result.invoke))) ||
            !result.invoke)) return false;
    }
    if (request.operation != PressControl && type == UIA_EditControlTypeId) {
        bool available = false;
        if (!pattern_available(element, UIA_IsValuePatternAvailablePropertyId, available)) return false;
        if (available) {
            if (FAILED(element->GetCurrentPatternAs(UIA_ValuePatternId, IID_PPV_ARGS(&result.value))) ||
                !result.value) return false;
            BOOL readonly = TRUE;
            if (FAILED(result.value->get_CurrentIsReadOnly(&readonly))) return false;
            if (readonly) result.value.Reset();
        }
    }
    return true;
}

struct ControlName { std::wstring name; bool press; bool type_text; };
struct Scan {
    bool complete = false;
    bool ambiguous = false;
    std::vector<ControlName> names;
    ComPtr<IUIAutomationElement> chosen;
    std::vector<int> chosen_id;
};

Scan scan_window(IUIAutomation* uia, IUIAutomationTreeWalker* walker,
                 IUIAutomationElement* root, const ApprovedRequest& request) {
    Scan result;
    std::vector<ComPtr<IUIAutomationElement>> pending;
    ComPtr<IUIAutomationElement> child;
    if (FAILED(walker->GetFirstChildElement(root, &child))) return result;
    if (child) pending.push_back(child);
    size_t visited = 0;
    auto deadline = Clock::now() + std::chrono::seconds(3);
    while (!pending.empty()) {
        if (++visited > max_nodes || Clock::now() >= deadline) return result;
        auto element = std::move(pending.back());
        pending.pop_back();
        Capabilities capabilities;
        if (!describe(element.Get(), request, capabilities)) return result;
        bool press = !!capabilities.invoke;
        bool type_text = !!capabilities.value;
        if (request.operation == ObserveWindow && (press || type_text) && !capabilities.name.empty()) {
            if (!within_window(uia, walker, root, element.Get(), request.target.pid, deadline)) return result;
            result.names.push_back({capabilities.name, press, type_text});
            if (result.names.size() >= max_controls) return result;
        } else if (request.operation != ObserveWindow && capabilities.name == request.control &&
            ((request.operation == PressControl && press) || (request.operation == TypeIntoControl && type_text))) {
            if (result.chosen) { result.ambiguous = true; return result; }
            if (!runtime_id(element.Get(), result.chosen_id)) return result;
            result.chosen = element;
        }
        ComPtr<IUIAutomationElement> sibling;
        if (FAILED(walker->GetNextSiblingElement(element.Get(), &sibling))) return result;
        if (sibling) pending.push_back(sibling);
        if (capabilities.children) {
            child.Reset();
            if (FAILED(walker->GetFirstChildElement(element.Get(), &child))) return result;
            if (child) pending.push_back(child);
        }
    }
    result.complete = Clock::now() < deadline;
    return result;
}

std::string json_string(const std::wstring& value) {
    std::string result = "\"";
    for (char ch : to_utf8(value)) {
        if (ch == '"' || ch == '\\') result.push_back('\\');
        result.push_back(ch);
    }
    result.push_back('"');
    return result;
}

std::string observation(const ApprovedRequest& request, const Scan& scan) {
    std::string result = "{\"app\":" + json_string(basename(request.target.image)) +
        ",\"window\":" + json_string(request.target.title) + ",\"controls\":[";
    bool first = true;
    for (const auto& control : scan.names) {
        if (!first) result += ',';
        first = false;
        result += "{\"name\":" + json_string(control.name) +
            ",\"press\":" + (control.press ? "true" : "false") +
            ",\"type_text\":" + (control.type_text ? "true" : "false") + "}";
    }
    result += std::string("],\"complete\":") + (scan.complete ? "true" : "false") + "}";
    return result;
}

bool target_still_selected(const ApprovedRequest& request, IUIAutomation* uia,
                           IUIAutomationElement* root) {
    if (!unchanged(request.target) || GetForegroundWindow() != request.target.window) return false;
    ComPtr<IUIAutomationElement> current;
    std::vector<int> id;
    return root_for(uia, request.target, current, id) && id == request.root_id &&
        same_element(uia, current.Get(), root);
}
}

extern "C" void* consilium_windows_control_choose(uintptr_t owner, int operation, const char* requester,
    const char* reason, const char* control, const char* text, char** message) noexcept {
    if (!message) return nullptr;
    *message = nullptr;
    try {
        HWND parent = reinterpret_cast<HWND>(owner);
        if (!owner_ready(parent) || operation < ObserveWindow || operation > TypeIntoControl) {
            *message = reply("The Consilium approval window is not ready. No action ran.");
            return nullptr;
        }
        auto request = std::make_unique<ApprovedRequest>();
        request->operation = static_cast<Operation>(operation);
        request->requester = from_utf8(requester);
        request->reason = from_utf8(reason);
        request->control = from_utf8(control);
        request->text = from_utf8(text);
        if (request->requester.empty() || request->reason.empty() ||
            (operation != ObserveWindow && request->control.empty()) ||
            (operation == TypeIntoControl && request->text.empty())) {
            *message = reply("The window request could not be decoded. No action ran.");
            return nullptr;
        }
        WindowList choices;
        if (!EnumWindows(collect_window, reinterpret_cast<LPARAM>(&choices)) ||
            !choices.complete || Clock::now() >= choices.deadline || choices.items.empty()) {
            *message = reply("No bounded list of eligible visible windows was available. Close unrelated windows or open the intended app and try again.");
            return nullptr;
        }
        std::sort(choices.items.begin(), choices.items.end(), [](const auto& a, const auto& b) {
            return dialog_label(a) < dialog_label(b);
        });
        size_t selected = 0;
        if (!select_window(parent, *request, choices, selected)) {
            *message = reply("Window control canceled or the native picker was unavailable. No action ran.");
            return nullptr;
        }
        request->target = std::move(choices.items[selected]);
        if (!unchanged(request->target)) {
            *message = reply("The selected window changed or closed. No action ran.");
            return nullptr;
        }
        return request.release();
    } catch (...) { *message = reply("The native window picker failed. No action ran."); return nullptr; }
}

extern "C" int consilium_windows_control_prepare(void* pointer, char** message) noexcept {
    if (!pointer || !message) return 0;
    *message = nullptr;
    try {
        auto& request = *static_cast<ApprovedRequest*>(pointer);
        Apartment apartment;
        ComPtr<IUIAutomation> uia;
        ComPtr<IUIAutomationElement> root;
        if (request.prepared || !unchanged(request.target) || FAILED(apartment.result) ||
            !automation(uia) || !root_for(uia.Get(), request.target, root, request.root_id)) {
            *message = reply("The selected window could not be verified with Windows UI Automation. No action ran.");
            return 0;
        }
        if (request.operation != ObserveWindow) {
            ComPtr<IUIAutomationTreeWalker> walker;
            if (FAILED(uia->get_RawViewWalker(&walker)) || !walker) {
                *message = reply("The selected window's accessibility tree was unavailable. No action ran.");
                return 0;
            }
            Scan scan = scan_window(uia.Get(), walker.Get(), root.Get(), request);
            if (!scan.complete || scan.ambiguous || !scan.chosen ||
                !within_window(uia.Get(), walker.Get(), root.Get(), scan.chosen.Get(), request.target.pid,
                               Clock::now() + std::chrono::seconds(2))) {
                *message = reply("The selected window did not contain one unambiguous matching control within the search limit. No action ran.");
                return 0;
            }
            request.control_id = std::move(scan.chosen_id);
        }
        request.prepared = true;
        return 1;
    } catch (...) { *message = reply("Windows UI Automation preflight failed. No action ran."); return 0; }
}

extern "C" int consilium_windows_control_confirm(uintptr_t owner, void* pointer, char** message) noexcept {
    if (!pointer || !message) return 0;
    *message = nullptr;
    try {
        auto& request = *static_cast<ApprovedRequest*>(pointer);
        HWND parent = reinterpret_cast<HWND>(owner);
        if (!request.prepared || request.approved || !owner_ready(parent) || !unchanged(request.target)) {
            *message = reply("The selected window or approval window changed. No action ran.");
            return 0;
        }
        if (!confirm_window(parent, request)) {
            *message = reply("Window control canceled. No action ran.");
            return 0;
        }
        if (!unchanged(request.target)) {
            *message = reply("The selected window changed or closed. No action ran.");
            return 0;
        }
        SetForegroundWindow(request.target.window);
        auto deadline = Clock::now() + std::chrono::seconds(1);
        while (GetForegroundWindow() != request.target.window && Clock::now() < deadline) Sleep(25);
        if (GetForegroundWindow() != request.target.window) {
            *message = reply("The selected window could not come forward. No action ran.");
            return 0;
        }
        request.approved = true;
        return 1;
    } catch (...) { *message = reply("The native window approval failed. No action ran."); return 0; }
}

extern "C" char* consilium_windows_control_perform(void* pointer) noexcept {
    if (!pointer) return reply("The window approval was unavailable. No action ran.");
    try {
        auto& request = *static_cast<ApprovedRequest*>(pointer);
        if (!request.approved || request.consumed) return reply("The window approval is unavailable or already used. No action ran.");
        request.consumed = true;
        Apartment apartment;
        ComPtr<IUIAutomation> uia;
        ComPtr<IUIAutomationElement> root;
        ComPtr<IUIAutomationTreeWalker> walker;
        std::vector<int> id;
        if (FAILED(apartment.result) || !unchanged(request.target) ||
            GetForegroundWindow() != request.target.window || !automation(uia) ||
            !root_for(uia.Get(), request.target, root, id) || id != request.root_id ||
            FAILED(uia->get_RawViewWalker(&walker)) || !walker) {
            return reply("The approved window changed or UI Automation is unavailable. No action ran.");
        }
        Scan scan = scan_window(uia.Get(), walker.Get(), root.Get(), request);
        if (!target_still_selected(request, uia.Get(), root.Get())) return reply("The approved window changed. No action ran.");
        if (request.operation == ObserveWindow) return reply(observation(request, scan));
        if (!scan.complete || scan.ambiguous || !scan.chosen || scan.chosen_id != request.control_id ||
            !within_window(uia.Get(), walker.Get(), root.Get(), scan.chosen.Get(), request.target.pid,
                           Clock::now() + std::chrono::seconds(2))) {
            return reply("The approved control changed, became ambiguous, or was unavailable. No action ran.");
        }
        Capabilities current;
        std::vector<int> current_id;
        if (!describe(scan.chosen.Get(), request, current) || current.name != request.control ||
            !runtime_id(scan.chosen.Get(), current_id) || current_id != request.control_id ||
            !within_window(uia.Get(), walker.Get(), root.Get(), scan.chosen.Get(), request.target.pid,
                           Clock::now() + std::chrono::seconds(2)) ||
            !target_still_selected(request, uia.Get(), root.Get())) {
            return reply("The approved control changed. No action ran.");
        }
        if (request.operation == PressControl && current.invoke) {
            return SUCCEEDED(current.invoke->Invoke()) ? reply("Pressed the approved control.") :
                reply("Windows UI Automation did not confirm the action. It won't be retried.");
        }
        if (request.operation == TypeIntoControl && current.value) {
            AutoString text;
            text.value = SysAllocStringLen(request.text.data(), static_cast<UINT>(request.text.size()));
            if (!text.value) return reply("The approved text could not be prepared. No action ran.");
            // Read only whether the field is empty, never return its contents. Do this immediately
            // before ValuePattern's whole-value operation; never substitute keyboard or clipboard.
            AutoString value;
            if (FAILED(current.value->get_CurrentValue(&value.value)) || !value.empty())
                return reply("The approved edit is not empty. No text was entered.");
            if (!on_input_desktop() || GetForegroundWindow() != request.target.window)
                return reply("The approved window changed. No action ran.");
            HRESULT status = current.value->SetValue(text.value);
            return SUCCEEDED(status) ? reply("Entered text in the approved empty edit.") :
                reply("Windows UI Automation did not confirm the action. It won't be retried.");
        }
        return reply("The approved control no longer supports that action. No action ran.");
    } catch (...) { return reply("Windows UI Automation failed. The action was not retried."); }
}

extern "C" void consilium_windows_control_free_selection(void* pointer) noexcept {
    delete static_cast<ApprovedRequest*>(pointer);
}

extern "C" void consilium_windows_control_free_reply(char* pointer) noexcept {
    std::free(pointer);
}
