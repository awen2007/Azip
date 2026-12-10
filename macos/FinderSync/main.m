#import <Cocoa/Cocoa.h>
#import <FinderSync/FinderSync.h>
#import <os/log.h>

static os_log_t AZipExtensionLog(void) {
    static os_log_t log;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        log = os_log_create("app.azip.desktop.finder", "Actions");
    });
    return log;
}

@interface AZipFinderSync : FIFinderSync
@end

@implementation AZipFinderSync

- (void)updateMonitoredDirectories {
    // Finder Sync does not cross mount points when monitoring "/". Register
    // every mounted volume explicitly so Desktop and external drives both work.
    NSMutableSet<NSURL *> *directories =
        [NSMutableSet setWithObject:[NSURL fileURLWithPath:@"/"]];
    NSArray<NSURL *> *volumes = [[NSFileManager defaultManager]
        mountedVolumeURLsIncludingResourceValuesForKeys:nil
        options:0];
    if (volumes) {
        [directories addObjectsFromArray:volumes];
    }
    [FIFinderSyncController defaultController].directoryURLs = directories;
}

- (void)volumesDidChange:(NSNotification *)notification {
    [self updateMonitoredDirectories];
}

- (instancetype)init {
    self = [super init];
    if (self) {
        [self updateMonitoredDirectories];
        NSNotificationCenter *notifications = [[NSWorkspace sharedWorkspace] notificationCenter];
        [notifications addObserver:self
                          selector:@selector(volumesDidChange:)
                              name:NSWorkspaceDidMountNotification
                            object:nil];
        [notifications addObserver:self
                          selector:@selector(volumesDidChange:)
                              name:NSWorkspaceDidUnmountNotification
                            object:nil];
        [notifications addObserver:self
                          selector:@selector(volumesDidChange:)
                              name:NSWorkspaceDidRenameVolumeNotification
                            object:nil];
    }
    return self;
}

- (void)dealloc {
    [[[NSWorkspace sharedWorkspace] notificationCenter] removeObserver:self];
}

- (NSMenu *)menuForMenuKind:(FIMenuKind)menuKind {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"AZip"];
    NSArray<NSURL *> *selected = [[FIFinderSyncController defaultController] selectedItemURLs];

    if (menuKind != FIMenuKindContextualMenuForItems || selected.count == 0) {
        return menu;
    }

    static NSSet<NSString *> *archiveExtensions;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        archiveExtensions = [NSSet setWithArray:@[
            @"zip", @"7z", @"rar", @"tar", @"gz", @"tgz", @"bz2", @"tbz", @"tbz2",
            @"xz", @"txz", @"zst", @"tzst", @"jar", @"ipa", @"apk", @"cbz"
        ]];
    });

    NSString *selectedName = selected.firstObject.lastPathComponent.lowercaseString;
    BOOL isSplitFirstVolume = [selectedName hasSuffix:@".zip.001"] ||
        [selectedName hasSuffix:@".7z.001"];
    if (selected.count == 1 &&
        ([archiveExtensions containsObject:selected.firstObject.pathExtension.lowercaseString] ||
         isSplitFirstVolume)) {
        NSMenuItem *extract = [[NSMenuItem alloc]
            initWithTitle:@"用 AZip 智能解压"
            action:@selector(quickExtract:)
            keyEquivalent:@""];
        extract.target = self;
        [menu addItem:extract];
    }

    NSMenuItem *compress = [[NSMenuItem alloc]
        initWithTitle:@"用 AZip 压缩"
        action:@selector(compressItems:)
        keyEquivalent:@""];
    compress.target = self;
    [menu addItem:compress];
    return menu;
}

- (void)quickExtract:(id)sender {
    NSArray<NSURL *> *selected = [[FIFinderSyncController defaultController] selectedItemURLs];
    os_log(AZipExtensionLog(), "quickExtract selected=%ld", (long)selected.count);
    if (selected.count == 1) {
        [self sendRequestWithAction:@"extract" paths:@[selected.firstObject.path]];
    }
}

- (void)compressItems:(id)sender {
    NSArray<NSURL *> *selected = [[FIFinderSyncController defaultController] selectedItemURLs];
    if (selected.count > 0) {
        NSMutableArray<NSString *> *paths = [NSMutableArray arrayWithCapacity:selected.count];
        for (NSURL *url in selected) {
            [paths addObject:url.path];
        }
        [self sendRequestWithAction:@"compress" paths:paths];
    }
}

- (void)sendRequestWithAction:(NSString *)action paths:(NSArray<NSString *> *)paths {
    NSURLComponents *components = [[NSURLComponents alloc] init];
    components.scheme = @"azip";
    components.host = @"request";

    NSMutableArray<NSURLQueryItem *> *queryItems = [NSMutableArray array];
    [queryItems addObject:[NSURLQueryItem queryItemWithName:@"id" value:NSUUID.UUID.UUIDString]];
    [queryItems addObject:[NSURLQueryItem queryItemWithName:@"action" value:action]];
    for (NSString *path in paths) {
        [queryItems addObject:[NSURLQueryItem queryItemWithName:@"path" value:path]];
    }
    components.queryItems = queryItems;

    NSURL *url = components.URL;
    if (url) {
        BOOL opened = [[NSWorkspace sharedWorkspace] openURL:url];
        os_log(AZipExtensionLog(), "AZip request action=%{public}@ opened=%d", action, opened);
    } else {
        os_log(AZipExtensionLog(), "Failed to construct AZip request URL");
    }
}

@end

extern int NSExtensionMain(int argc, const char *argv[]);

int main(int argc, const char *argv[]) {
    return NSExtensionMain(argc, argv);
}
