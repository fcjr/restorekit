// Check the same volume predicate as Apple's bless. ASR owns signing.
// https://github.com/apple-oss-distributions/bless/blob/main/personalize.m
#import <Foundation/Foundation.h>
#include <dlfcn.h>

@protocol VolumePersonalization
+ (instancetype)sharedController;
- (BOOL)volumeHasBeenPersonalized:(NSURL *)volume prebootFolder:(NSURL *)preboot;
@end

// Passing two null paths checks availability before the firmware erase.
int rk_personalized(const char *system, const char *preboot) {
    @autoreleasepool {
        static void *framework;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            framework = dlopen("/System/Library/PrivateFrameworks/"
                               "OSPersonalization.framework/OSPersonalization", RTLD_LOCAL | RTLD_LAZY);
        });
        if (!framework) return -1;
        Class cls = NSClassFromString(@"OSPersonalizationController");
        if (![cls respondsToSelector:@selector(sharedController)]) return -1;
        id<VolumePersonalization> controller = [cls sharedController];
        if (![(id)controller respondsToSelector:@selector(volumeHasBeenPersonalized:prebootFolder:)])
            return -1;
        if (!system && !preboot) return 1;
        NSURL *volume = [NSURL fileURLWithPath:@(system) isDirectory:YES];
        NSURL *folder = [NSURL fileURLWithPath:@(preboot) isDirectory:YES];
        return [controller volumeHasBeenPersonalized:volume prebootFolder:folder] ? 1 : 0;
    }
}
