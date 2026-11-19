// Linked only into the native measurement executable. Querying the content view activates AccessKit.
#import <AppKit/AppKit.h>
#import <mach/mach.h>

static void walk(id element, NSHashTable *seen, NSUInteger *cells, BOOL *first, BOOL *last) {
    if (!element || [seen containsObject:element]) return;
    [seen addObject:element];
    if ([[element accessibilityRole] isEqual:NSAccessibilityCellRole]) ++*cells;
    for (id value in @[[element accessibilityTitle] ?: @"", [element accessibilityLabel] ?: @"", [element accessibilityValue] ?: @""]) {
        if ([value isKindOfClass:NSString.class]) {
            *first |= [value containsString:@"Tuile 00000"];
            *last |= [value containsString:@"Tuile 99999"];
        }
    }
    for (id child in [element accessibilityChildren]) walk(child, seen, cells, first, last);
}

__attribute__((constructor)) static void observe(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [NSTimer scheduledTimerWithTimeInterval:0.085 repeats:YES block:^(NSTimer *timer) {
            (void)timer;
            NSWindow *window = NSApp.mainWindow ?: NSApp.windows.firstObject;
            if (!window.contentView) return;
            if (window.level != NSFloatingWindowLevel) {
                window.level = NSFloatingWindowLevel;
                [window orderFrontRegardless];
            }
            NSHashTable *seen = [NSHashTable hashTableWithOptions:NSPointerFunctionsObjectPointerPersonality];
            NSUInteger cells = 0;
            BOOL first = NO, last = NO;
            walk(window.contentView, seen, &cells, &first, &last);
            if (!cells) return;
            task_vm_info_data_t info = {0};
            mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
            if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count) != KERN_SUCCESS) abort();
            printf("ax %lu %lu %d %d %llu\n", (unsigned long)seen.count, (unsigned long)cells,
                   first, last, (unsigned long long)info.phys_footprint);
            fflush(stdout);
        }];
    });
}
