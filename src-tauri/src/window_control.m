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

static NSArray *candidateWindows(void) {
    NSMutableArray *windows = [NSMutableArray array];
    NSRunningApplication *selfApp = NSRunningApplication.currentApplication;
    NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 2;
    for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
        if (NSProcessInfo.processInfo.systemUptime >= deadline) break;
        if (app.activationPolicy != NSApplicationActivationPolicyRegular || app.terminated ||
            app.processIdentifier == selfApp.processIdentifier ||
            [app.bundleIdentifier isEqualToString:@"io.github.ag3nt47.consilium"] ||
            [app.bundleIdentifier isEqualToString:selfApp.bundleIdentifier]) continue;
        id application = CFBridgingRelease(AXUIElementCreateApplication(app.processIdentifier));
        AXUIElementRef axApp = (__bridge AXUIElementRef)application;
        for (id item in elements(axApp, kAXWindowsAttribute)) {
            if (CFGetTypeID((__bridge CFTypeRef)item) != AXUIElementGetTypeID()) continue;
            AXUIElementRef window = (__bridge AXUIElementRef)item;
            if ([attribute(window, kAXMinimizedAttribute) isEqual:@YES]) continue;
            NSString *title = nameOf(window);
            NSString *label = [NSString stringWithFormat:@"%@ — %@", app.localizedName ?: @"App", title];
            [windows addObject:@{@"app": app, @"application": application,
                                 @"window": item, @"label": label}];
            if (windows.count == 80 || NSProcessInfo.processInfo.systemUptime >= deadline) return windows;
        }
    }
    return windows;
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
        NSArray *windows = candidateWindows();
        if (!windows.count) return reply(@"Open a window in another app and try again.");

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
        NSAlert *alert = [NSAlert new];
        alert.messageText = [NSString stringWithFormat:@"%@ requests window control",
                             [NSString stringWithUTF8String:requester]];
        alert.informativeText = [NSString stringWithFormat:@"%@\n\nReason: %@", description,
                                 [NSString stringWithUTF8String:reason]];
        NSPopUpButton *picker = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(0, 0, 410, 28) pullsDown:NO];
        [picker addItemWithTitle:@"Select a window…"];
        NSUInteger index = 0;
        for (NSDictionary *item in windows) {
            // NSPopUpButton deduplicates identical titles. Preserve one row per AX window.
            [picker addItemWithTitle:[NSString stringWithFormat:@"%lu. %@", (unsigned long)++index, item[@"label"]]];
        }
        alert.accessoryView = picker;
        [alert addButtonWithTitle:@"Allow once"];
        [alert addButtonWithTitle:@"Cancel"];
        if ([alert runModal] != NSAlertFirstButtonReturn || picker.indexOfSelectedItem < 1) {
            return reply(@"Window control canceled. No action ran.");
        }
        NSDictionary *choice = windows[(NSUInteger)picker.indexOfSelectedItem - 1];
        NSRunningApplication *app = choice[@"app"];
        AXUIElementRef application = (__bridge AXUIElementRef)choice[@"application"];
        AXUIElementRef window = (__bridge AXUIElementRef)choice[@"window"];
        if (app.terminated || ![elements(application, kAXWindowsAttribute) containsObject:choice[@"window"]]) {
            return reply(@"The selected window closed. No action ran.");
        }
        BOOL complete = NO;
        NSArray *controls = findControls(window, target, operation, &complete);
        if (operation == ObserveWindow) {
            NSMutableArray *names = [NSMutableArray array];
            for (NSDictionary *item in controls) {
                [names addObject:@{@"name": item[@"name"], @"press": item[@"press"], @"type_text": item[@"type_text"]}];
            }
            NSData *json = [NSJSONSerialization dataWithJSONObject:@{
                @"window": choice[@"label"], @"controls": names, @"complete": @(complete),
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
