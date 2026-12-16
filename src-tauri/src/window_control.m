#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <string.h>

typedef NS_ENUM(int, ControlOperation) {
    ObserveWindow,
    PressControl,
    TypeIntoControl,
};

static id attribute(AXUIElementRef element, CFStringRef key) {
    CFTypeRef value = NULL;
    if (AXUIElementCopyAttributeValue(element, key, &value) != kAXErrorSuccess) {
        return nil;
    }
    return CFBridgingRelease(value);
}

static NSArray *elements(AXUIElementRef element, CFStringRef key) {
    id value = attribute(element, key);
    return [value isKindOfClass:[NSArray class]] ? value : @[];
}

static NSString *nameOf(AXUIElementRef element) {
    for (id key in @[(__bridge id)kAXTitleAttribute, (__bridge id)kAXDescriptionAttribute,
                     (__bridge id)kAXRoleAttribute]) {
        id value = attribute(element, (__bridge CFStringRef)key);
        if (![value isKindOfClass:[NSString class]]) continue;
        NSString *name = [value stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (name.length > 0 && name.length <= 160 &&
            [name rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location == NSNotFound) {
            return name;
        }
    }
    return @"";
}

static BOOL supportsPress(AXUIElementRef element) {
    CFArrayRef names = NULL;
    if (AXUIElementCopyActionNames(element, &names) != kAXErrorSuccess) return NO;
    NSArray *actions = CFBridgingRelease(names);
    return [actions containsObject:(__bridge id)kAXPressAction];
}

static BOOL supportsTyping(AXUIElementRef element) {
    NSString *role = attribute(element, kAXRoleAttribute);
    if (![@[(__bridge id)kAXTextFieldRole, (__bridge id)kAXTextAreaRole,
             (__bridge id)kAXComboBoxRole] containsObject:role ?: @""]) return NO;
    if ([attribute(element, kAXSubroleAttribute) isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return NO;
    Boolean settable = false;
    if (AXUIElementIsAttributeSettable(element, kAXSelectedTextAttribute, &settable) == kAXErrorSuccess && settable) {
        return YES;
    }
    return AXUIElementIsAttributeSettable(element, kAXValueAttribute, &settable) == kAXErrorSuccess && settable;
}

static AXError insertText(AXUIElementRef element, NSString *text) {
    if (!supportsTyping(element)) return kAXErrorAttributeUnsupported;
    Boolean settable = false;
    if (AXUIElementIsAttributeSettable(element, kAXSelectedTextAttribute, &settable) == kAXErrorSuccess && settable) {
        return AXUIElementSetAttributeValue(element, kAXSelectedTextAttribute, (__bridge CFStringRef)text);
    }
    // Some native fields expose a writable value but no selection. An empty field can be
    // populated without overwriting an existing value.
    if ([attribute(element, kAXValueAttribute) isEqual:@""]) {
        return AXUIElementSetAttributeValue(element, kAXValueAttribute, (__bridge CFStringRef)text);
    }
    return kAXErrorAttributeUnsupported;
}

static BOOL isWithinWindow(AXUIElementRef element, AXUIElementRef window) {
    id parent = attribute(element, kAXWindowAttribute);
    if (parent) return CFEqual((__bridge CFTypeRef)parent, window);
    for (NSUInteger depth = 0; depth < 24; depth++) {
        parent = attribute(element, kAXParentAttribute);
        if (!parent || CFGetTypeID((__bridge CFTypeRef)parent) != AXUIElementGetTypeID()) return NO;
        if (CFEqual((__bridge CFTypeRef)parent, window)) return YES;
        element = (__bridge AXUIElementRef)parent;
    }
    return NO;
}

// The traversal budget also bounds requests for apps with very large accessibility trees.
static NSArray *findControls(AXUIElementRef window, NSString *wanted,
                             ControlOperation op, BOOL *complete) {
    NSMutableArray<NSDictionary *> *controls = [NSMutableArray array];
    NSArray *initial = elements(window, kAXChildrenAttribute);
    if (initial.count > 250) return @[];
    NSMutableArray *pending = [initial mutableCopy];
    NSMutableSet *visited = [NSMutableSet set];
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 2;
    while (pending.count) {
        if (visited.count >= 250 || NSProcessInfo.processInfo.systemUptime >= deadline) {
            return controls;
        }
        id node = pending.lastObject;
        [pending removeLastObject];
        if (CFGetTypeID((__bridge CFTypeRef)node) != AXUIElementGetTypeID() ||
            [visited containsObject:node]) continue;
        [visited addObject:node];
        AXUIElementRef element = (__bridge AXUIElementRef)node;
        // Child windows, sheets and menus may have their own approval boundary.
        id role = attribute(element, kAXRoleAttribute);
        if ([@[(__bridge id)kAXWindowRole, (__bridge id)kAXSheetRole, (__bridge id)kAXMenuRole]
            containsObject:role ?: @""]) continue;
        if (!isWithinWindow(element, window)) continue;
        NSString *name = nameOf(element);
        if (name.length && (op == ObserveWindow || [name isEqualToString:wanted])) {
            BOOL press = op != TypeIntoControl && supportsPress(element);
            BOOL type = op != PressControl && supportsTyping(element);
            if (press || type) {
                [controls addObject:@{@"element": node, @"name": name, @"press": @(press), @"type_text": @(type)}];
                if ((op == ObserveWindow && controls.count >= 60) ||
                    (op != ObserveWindow && controls.count > 1)) return controls;
            }
        }
        NSArray *children = elements(element, kAXChildrenAttribute);
        if (pending.count + children.count > 250) return controls;
        [pending addObjectsFromArray:children];
    }
    *complete = YES;
    return controls;
}

static NSArray<NSRunningApplication *> *targetApplications(void) {
    NSMutableArray *apps = [NSMutableArray array];
    NSRunningApplication *selfApp = NSRunningApplication.currentApplication;
    for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
        if (app.activationPolicy != NSApplicationActivationPolicyRegular || app.terminated ||
            app.processIdentifier == selfApp.processIdentifier ||
            [app.bundleIdentifier isEqualToString:@"io.github.ag3nt47.consilium"] ||
            [app.bundleIdentifier isEqualToString:selfApp.bundleIdentifier]) continue;
        [apps addObject:app];
    }
    return [apps sortedArrayUsingComparator:^NSComparisonResult(NSRunningApplication *a, NSRunningApplication *b) {
        return [a.localizedName ?: @"" localizedStandardCompare:b.localizedName ?: @""];
    }];
}

static BOOL bringForward(NSRunningApplication *app) {
    NSURL *bundle = app.bundleURL;
    if (app.terminated || !bundle) return NO;
    if (app.hidden) [app unhide];
    NSWorkspaceOpenConfiguration *configuration = [NSWorkspaceOpenConfiguration configuration];
    configuration.activates = YES;
    configuration.addsToRecentItems = NO;
    configuration.createsNewApplicationInstance = NO;
    [NSWorkspace.sharedWorkspace openApplicationAtURL:bundle configuration:configuration completionHandler:nil];
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 2;
    while (!app.terminated && NSProcessInfo.processInfo.systemUptime < deadline) {
        if (NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == app.processIdentifier) return YES;
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.03]];
    }
    return NO;
}

static NSArray *candidateWindows(AXUIElementRef application) {
    NSMutableArray *windows = [NSMutableArray array];
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 2;
    for (id item in elements(application, kAXWindowsAttribute)) {
        if (CFGetTypeID((__bridge CFTypeRef)item) != AXUIElementGetTypeID()) continue;
        AXUIElementRef window = (__bridge AXUIElementRef)item;
        if (![attribute(window, kAXMinimizedAttribute) isEqual:@YES]) {
            [windows addObject:@{@"window": item, @"title": nameOf(window)}];
        }
        if (windows.count == 80 || NSProcessInfo.processInfo.systemUptime >= deadline) break;
    }
    return windows;
}

static NSArray *activatedWindows(NSRunningApplication *app, AXUIElementRef application) {
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 1.5;
    // The workspace can report a focus change before the selected app publishes its AX windows.
    while (NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == app.processIdentifier) {
        NSArray *windows = candidateWindows(application);
        if (windows.count || NSProcessInfo.processInfo.systemUptime >= deadline) return windows;
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.04]];
    }
    return @[];
}

static NSInteger selectItem(NSString *title, NSString *detail, NSString *placeholder,
                            NSArray<NSString *> *items, NSString *confirm) {
    NSAlert *alert = [NSAlert new];
    alert.messageText = title;
    alert.informativeText = detail;
    NSPopUpButton *picker = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(0, 0, 410, 28) pullsDown:NO];
    [picker addItemWithTitle:placeholder];
    NSUInteger index = 0;
    for (NSString *item in items) {
        // NSPopUpButton deduplicates equal display titles.
        [picker addItemWithTitle:[NSString stringWithFormat:@"%lu. %@", (unsigned long)++index, item]];
    }
    alert.accessoryView = picker;
    [alert addButtonWithTitle:confirm];
    [alert addButtonWithTitle:@"Cancel"];
    if ([alert runModal] != NSAlertFirstButtonReturn) return -1;
    return picker.indexOfSelectedItem - 1;
}

static char *reply(NSString *message) {
    return strdup(message.UTF8String ?: "Window control returned no text.");
}

// Called on the AppKit main thread. The modal lets the human select the actual window and
// explicitly approve one operation. Nothing from the transcript can pick a window or click Allow.
char *consilium_control_window(int operation, const char *requester, const char *reason,
                               const char *control, const char *text) {
    @autoreleasepool {
        if (operation < ObserveWindow || operation > TypeIntoControl) return reply(@"Unknown operation.");
        if (!AXIsProcessTrusted()) {
            NSDictionary *options = @{(__bridge id)kAXTrustedCheckOptionPrompt: @YES};
            AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
            return reply(@"Enable Consilium in System Settings → Privacy & Security → Accessibility, then ask the AI for a new request.");
        }
        // The timeout on an application element would not apply to its child elements.
        id system = CFBridgingRelease(AXUIElementCreateSystemWide());
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)system, 0.2f);
        NSString *target = [NSString stringWithUTF8String:control];
        NSString *input = [NSString stringWithUTF8String:text];
        NSString *description;
        switch (operation) {
            case ObserveWindow:
                description = @"Read the selected window’s title and accessible control names into this conversation.";
                break;
            case PressControl:
                description = [NSString stringWithFormat:@"Press the control named “%@”.", target];
                break;
            default:
                description = [NSString stringWithFormat:@"Insert this text at the selection in “%@”:\n%@", target, input];
                break;
        }
        NSString *title = [NSString stringWithFormat:@"%@ requests window control",
                           [NSString stringWithUTF8String:requester]];
        NSString *detail = [NSString stringWithFormat:@"%@\n\nReason: %@", description, [NSString stringWithUTF8String:reason]];
        NSArray<NSRunningApplication *> *apps = targetApplications();
        if (!apps.count) return reply(@"Open a window in another app and try again.");
        NSMutableArray *appNames = [NSMutableArray array];
        for (NSRunningApplication *app in apps) {
            [appNames addObject:app.localizedName ?: app.bundleIdentifier ?: @"App"];
        }
        NSInteger appIndex = selectItem(title, @"Choose an app to bring forward and find its windows.",
                                        @"Select an app…", appNames, @"Choose app");
        if (appIndex < 0) return reply(@"Window control canceled. No action ran.");
        NSRunningApplication *app = apps[(NSUInteger)appIndex];
        if (!bringForward(app)) return reply(@"The chosen app could not come forward. No action ran.");
        id axApp = CFBridgingRelease(AXUIElementCreateApplication(app.processIdentifier));
        AXUIElementRef application = (__bridge AXUIElementRef)axApp;
        NSArray *windows = activatedWindows(app, application);
        if (!windows.count) return reply(@"Open a window in the chosen app and try again.");
        if (!bringForward(NSRunningApplication.currentApplication)) {
            return reply(@"The approval window could not come forward. No action ran.");
        }
        NSString *windowDetail = [NSString stringWithFormat:@"%@\n\nApp: %@", detail, appNames[(NSUInteger)appIndex]];
        NSInteger windowIndex = selectItem(title, windowDetail, @"Select a window…",
                                          [windows valueForKey:@"title"], @"Allow once");
        if (windowIndex < 0) return reply(@"Window control canceled. No action ran.");
        NSDictionary *choice = windows[(NSUInteger)windowIndex];
        AXUIElementRef window = (__bridge AXUIElementRef)choice[@"window"];
        if (!bringForward(app) || ![[activatedWindows(app, application) valueForKey:@"window"] containsObject:choice[@"window"]] ||
            ![nameOf(window) isEqual:choice[@"title"]]) {
            return reply(@"The selected window changed or closed. No action ran.");
        }
        BOOL complete = NO;
        NSArray *controls = findControls(window, target, operation, &complete);
        if (operation == ObserveWindow) {
            NSMutableArray *names = [NSMutableArray array];
            for (NSDictionary *item in controls) {
                [names addObject:@{@"name": item[@"name"], @"press": item[@"press"], @"type_text": item[@"type_text"]}];
            }
            NSData *json = [NSJSONSerialization dataWithJSONObject:@{
                @"app": appNames[(NSUInteger)appIndex], @"window": choice[@"title"],
                @"controls": names, @"complete": @(complete),
            } options:NSJSONWritingSortedKeys error:NULL];
            return reply([[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding]);
        }
        if (!complete || controls.count != 1) {
            return reply(@"The selected window did not contain one unambiguous matching control within the search limit. No action ran.");
        }
        AXUIElementRef element = (__bridge AXUIElementRef)controls.firstObject[@"element"];
        if (!isWithinWindow(element, window) || ![nameOf(element) isEqualToString:target]) {
            return reply(@"The selected control changed. No action ran.");
        }
        AXError result = operation == PressControl
            ? AXUIElementPerformAction(element, kAXPressAction)
            : insertText(element, input);
        return result == kAXErrorSuccess
            ? reply(operation == PressControl ? @"Pressed the approved control." : @"Inserted text into the approved control.")
            : reply([NSString stringWithFormat:@"The app did not confirm the action (Accessibility error %d).", result]);
    }
}
