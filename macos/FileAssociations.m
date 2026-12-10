#import <Cocoa/Cocoa.h>
#import <CoreServices/CoreServices.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <string.h>

static void AZipWriteError(char *output, size_t capacity, NSString *message) {
    if (output == NULL || capacity == 0) return;
    const char *text = message.UTF8String ?: "未知错误";
    strlcpy(output, text, capacity);
}

int AZipSetDefaultHandler(const char *uti_identifier, const char *bundle_identifier,
                          char *error_output, size_t error_capacity) {
    @autoreleasepool {
        if (uti_identifier == NULL || bundle_identifier == NULL) return -1;
        NSString *uti = @(uti_identifier);
        NSString *bundle = @(bundle_identifier);
        NSURL *application = [NSWorkspace.sharedWorkspace URLForApplicationWithBundleIdentifier:bundle];
        if (application == nil) {
            AZipWriteError(error_output, error_capacity,
                           [NSString stringWithFormat:@"找不到目标应用（%@），请先安装并启动该应用", bundle]);
            return -2;
        }

        if ([NSWorkspace.sharedWorkspace respondsToSelector:@selector(setDefaultApplicationAtURL:toOpenContentType:completionHandler:)]) {
            UTType *contentType = [UTType typeWithIdentifier:uti];
            if (contentType == nil) {
                AZipWriteError(error_output, error_capacity, @"无法识别文件类型");
                return -3;
            }
            dispatch_semaphore_t completed = dispatch_semaphore_create(0);
            __block NSError *completionError = nil;
            [NSWorkspace.sharedWorkspace setDefaultApplicationAtURL:application
                                                  toOpenContentType:contentType
                                                  completionHandler:^(NSError *error) {
                completionError = error;
                dispatch_semaphore_signal(completed);
            }];
            if (dispatch_semaphore_wait(completed, dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC)) != 0) {
                AZipWriteError(error_output, error_capacity, @"等待系统确认默认应用超时，请检查是否有待确认的系统对话框");
                return -4;
            }
            if (completionError != nil) {
                NSError *underlying = completionError.userInfo[NSUnderlyingErrorKey];
                if ([underlying.domain isEqualToString:NSOSStatusErrorDomain] && underlying.code == userCanceledErr) {
                    AZipWriteError(error_output, error_capacity, @"已取消默认应用修改");
                } else {
                    AZipWriteError(error_output, error_capacity, completionError.localizedDescription);
                }
                return -5;
            }
            return 0;
        }

        OSStatus status = LSSetDefaultRoleHandlerForContentType(
            (__bridge CFStringRef)uti,
            kLSRolesViewer,
            (__bridge CFStringRef)bundle
        );
        if (status != noErr) {
            AZipWriteError(error_output, error_capacity,
                           [NSString stringWithFormat:@"LaunchServices 错误 %d", (int)status]);
            return (int)status;
        }
        return 0;
    }
}
