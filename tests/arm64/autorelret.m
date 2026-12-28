// libobjc's hand-over of returned objects (objc_autoreleaseReturnValue and the functions that claim its result) and the
// rest of what it keeps in thread-local variables: autorelease pools, @synchronized, +initialize. x86Sim reads libobjc's
// calls for those variables as loads and stores (linux/arm64jit/objc.cpp tls_find); one wrong step there is a wrong retain
// count in every app, so each path is checked by the counts it leaves, the two variables themselves (keys 0x2c and 0x2d)
// and x19-x28. autorelret.expected is the output in Apple's simulator; under x86Sim compare line by line
// (tests/arm64/run.sh tests/arm64/autorelret.sim 2>/dev/null | diff - tests/arm64/autorelret.expected), also with libobjc's
// own options set (OBJC_DEBUG_POOL_ALLOCATION=YES, OBJC_DISABLE_AUTORELEASE_COALESCING=YES, ...: the same output).
// Line of the first part: <producer> <class> <what was pending>: per claiming function and call site (its place behind the
// producer's call; m: with the "mov x29, x29" marker) the retains the object gained right then, "/" after the pool was
// popped, the variables: 0 clear, or whose object, its low bits and the call site it returned to (x: elsewhere).
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#include <pthread.h>
#include <sys/wait.h>
#include <unistd.h>

id objc_autoreleaseReturnValue(id), objc_retainAutoreleaseReturnValue(id), objc_autorelease(id), objc_retain(id);
id objc_claimAutoreleasedReturnValue(id), objc_retainAutoreleasedReturnValue(id), objc_unsafeClaimAutoreleasedReturnValue(id);
void objc_release(id), *objc_autoreleasePoolPush(void), objc_autoreleasePoolPop(void *);
int objc_sync_enter(id), objc_sync_exit(id);
id _objc_rootRetain(id);  // no message: an uninitialized class stays so

typedef id (*Fn)(id);
static id nothing(id o) { return o; }

// site_NAME(object, producer, consumer): the two calls with GAP between them; -1 if a callee-saved register changed.
// The producer returns to kAfter bytes behind the start
#define SITE(NAME, GAP)                                                                                                 \
    __asm__(".text\n .p2align 2\n _site_" NAME ":\n .cfi_startproc\n stp x29, x30, [sp, #-0x60]!\n mov x29, sp\n"        \
            " .cfi_def_cfa x29, 0x60\n .cfi_offset x29, -0x60\n .cfi_offset x30, -0x58\n"                                 \
            " stp x19, x20, [sp, #0x10]\n stp x21, x22, [sp, #0x20]\n stp x23, x24, [sp, #0x30]\n"                        \
            " stp x25, x26, [sp, #0x40]\n stp x27, x28, [sp, #0x50]\n"                                                    \
            " .cfi_offset x19, -0x50\n .cfi_offset x20, -0x48\n .cfi_offset x21, -0x40\n .cfi_offset x22, -0x38\n"        \
            " .cfi_offset x23, -0x30\n .cfi_offset x24, -0x28\n .cfi_offset x25, -0x20\n .cfi_offset x26, -0x18\n"        \
            " .cfi_offset x27, -0x10\n .cfi_offset x28, -0x8\n"                                                           \
            " mov x19, x2\n mov x20, #20\n mov x21, #21\n mov x22, #22\n mov x23, #23\n mov x24, #24\n mov x25, #25\n"    \
            " mov x26, #26\n mov x27, #27\n mov x28, #28\n"                                                               \
            " blr x1\n" GAP " blr x19\n"                                                                                         \
            " cmp x20, #20\n ccmp x21, #21, #0, eq\n ccmp x22, #22, #0, eq\n ccmp x23, #23, #0, eq\n"                    \
            " ccmp x24, #24, #0, eq\n ccmp x25, #25, #0, eq\n ccmp x26, #26, #0, eq\n ccmp x27, #27, #0, eq\n"           \
            " ccmp x28, #28, #0, eq\n csinv x0, x0, xzr, eq\n"                                                            \
            " ldp x19, x20, [sp, #0x10]\n ldp x21, x22, [sp, #0x20]\n ldp x23, x24, [sp, #0x30]\n"                        \
            " ldp x25, x26, [sp, #0x40]\n ldp x27, x28, [sp, #0x50]\n ldp x29, x30, [sp], #0x60\n ret\n .cfi_endproc\n")
SITE("4", "");
SITE("8", " nop\n");
SITE("8m", " mov x29, x29\n");
SITE("12", " nop\n nop\n");
SITE("12m", " mov x29, x29\n nop\n");
enum { kAfter = 18 * 4 };
extern id site_4(id, Fn, Fn), site_8(id, Fn, Fn), site_8m(id, Fn, Fn), site_12(id, Fn, Fn), site_12m(id, Fn, Fn);
static const struct { const char *name; id (*call)(id, Fn, Fn); } kSites[] = {
    {"4", site_4}, {"8", site_8}, {"8m", site_8m}, {"12", site_12}, {"12m", site_12m}};

static int g_dealloc, g_retain, g_release, g_autorelease;
@interface Plain : NSObject @end
@implementation Plain
- (void)dealloc { g_dealloc++; [super dealloc]; }
@end
// its own retain / release / autorelease: libobjc must send them
@interface Custom : NSObject { @public int n; void (^onAutorelease)(void); } @end
@implementation Custom
- (id)retain { g_retain++; n++; return self; }
- (oneway void)release { g_release++; if (!n--) [self dealloc]; }
- (id)autorelease { g_autorelease++; if (onAutorelease) onAutorelease(); return [super autorelease]; }
- (NSUInteger)retainCount { return n + 1; }
- (void)dealloc { g_dealloc++; [super dealloc]; }
@end

static id g_a, g_b;  // the object of a case, and the one that was pending before it
static long count(id o) { return !o || (long)o < 0 || (long)[o retainCount] < 0 ? 0 : (long)[o retainCount]; }  // 0: not counted
static const char *vars(void)
{
    static char s[80];
    const uintptr_t v = (uintptr_t)pthread_getspecific(0x2c), at = (uintptr_t)pthread_getspecific(0x2d), o = v & ~3ul;
    if (!v && !at) return "0";
    const char *who = v == ~0ul ? "off" : !o ? "none" : o == ((uintptr_t)g_a & ~3ul) ? "a" : o == ((uintptr_t)g_b & ~3ul) ? "b" : "?";
    const char *site = at ? "x" : "0";
    for (int i = 0; i < 5; i++)
        if (at == (uintptr_t)kSites[i].call + kAfter) site = kSites[i].name;
    snprintf(s, sizeof s, "%s%lu@%s", who, v & 3, site);
    return s;
}

static void paths(void)
{
    static const struct { const char *name; Fn f; } prod[] = {{"autorelease", objc_autoreleaseReturnValue}, {"retainAutorelease", objc_retainAutoreleaseReturnValue}, {"plain", nothing}};
    static const struct { const char *name; Fn f; } cons[] = {{"claim", objc_claimAutoreleasedReturnValue}, {"retain", objc_retainAutoreleasedReturnValue}, {"unsafe", objc_unsafeClaimAutoreleasedReturnValue}, {"none", nothing}};
    static const char *kinds[] = {"Plain", "Custom", "tagged", "nil", "fresh", "constant"};
    const id tagged = [NSNumber numberWithInt:getpid() + 1000];
    static const char *before[] = {"nothing", "b", "b-custom"};
    int fresh = 0;
    for (int p = 0; p < 3; p++)
        for (int k = 0; k < 6; k++)
            for (int w = 0; w < 3; w++) {
                printf("%s %s %s:", prod[p].name, kinds[k], before[w]);
                for (int c = 0; c < 4; c++) {
                    printf(" %s", cons[c].name);
                    for (int s = 0; s < 5; s++) {
                        const long base = k == 0 || k == 1 || k == 4 ? 3 : 0;  // its retains here
                        void *pool = objc_autoreleasePoolPush();
                        Class cls = Plain.class;
                        if (k == 4) {  // a class nobody has sent a message to: +initialize runs inside the producer
                            char name[32];
                            snprintf(name, sizeof name, "Fresh%d", fresh++);
                            objc_registerClassPair(cls = objc_allocateClassPair(Plain.class, name, 0));
                        }
                        g_a = k == 2 ? tagged : k == 3 ? nil : k == 5 ? @"constant" : k == 1 ? [Custom new] : class_createInstance(cls, 0);
                        g_b = w == 2 ? [Custom new] : [Plain new];
                        if (k < 2) objc_retain(g_a), objc_retain(g_a);
                        else if (k == 4) _objc_rootRetain(g_a), _objc_rootRetain(g_a);
                        for (int i = 0; i < 2; i++) objc_retain(g_b);
                        if (w) site_8m(g_b, objc_autoreleaseReturnValue, nothing);
                        const id r = kSites[s].call(g_a, prod[p].f, cons[c].f);
                        printf(" %s", vars());
                        printf(",%+ld", count(g_a) - base);
                        if (r != g_a) printf(",RETURNED %s", (long)r == -1 ? "a changed register" : "something else");
                        objc_autoreleasePoolPop(pool);
                        printf("/%+ld", count(g_a) - base);
                        if (w) printf("b%+ld", count(g_b) - 3);
                        if (strcmp(vars(), "0")) printf(" LEFT %s", vars());
                        while (base && count(g_a) > 1) objc_release(g_a);
                        while (count(g_b) > 1) objc_release(g_b);
                        const int d = g_dealloc;
                        if (base) objc_release(g_a);
                        objc_release(g_b);
                        if (g_dealloc - d != 1 + !!base) printf(" FREED %d", g_dealloc - d);
                    }
                }
                printf("\n");
            }
    printf("messages to Custom: retain %d release %d autorelease %d\n", g_retain, g_release, g_autorelease);
}

@interface Throws : NSObject @end
static int g_init;
@implementation Throws
+ (void)initialize { g_init++; [NSException raise:@"init" format:@"+initialize"]; }
@end
@interface Nested : Plain @end
@implementation Nested  // +initialize returns objects of its own class, and leaves one pending
+ (void)initialize
{
    g_init++;
    site_4(class_createInstance(self, 0), objc_autoreleaseReturnValue, objc_claimAutoreleasedReturnValue);
    g_b = [Plain new];
    site_4(g_b, objc_autoreleaseReturnValue, nothing);
}
@end

__attribute__((noinline)) static id thrower(id o) { [NSException raise:@"x" format:@"thrower"]; return o; }

static void *run_block(void *b)
{
    void *pool = objc_autoreleasePoolPush();
    ((void (^)(void))b)();
    objc_autoreleasePoolPop(pool);
    return NULL;
}
// in a thread of its own: the variables start clear, and a pool around it is popped at its end
static void alone(void (^b)(void))
{
    pthread_t t;
    pthread_create(&t, NULL, run_block, b), pthread_join(t, NULL);
}

static void exceptions(void)
{
    g_a = [Plain new], objc_retain(g_a), objc_retain(g_a);
    alone(^{  // thrown by the caller while its result is pending
        @try { site_4(g_a, objc_autoreleaseReturnValue, thrower); } @catch (NSException *e) { printf("throw over a pending object: %s", e.name.UTF8String); }
        printf(" %+ld %s\n", count(g_a) - 3, vars());
    });
    printf("%+ld\n", count(g_a) - 3);
    objc_retain(g_a);
    // thrown by an object's own -autorelease: called for it, and for the one pending before another
    Custom *c = [Custom new];
    c->n = 19, g_b = c;
    void (^raise)(void) = ^{ [NSException raise:@"own" format:@"-autorelease"]; };
    for (int s = 0; s < 5; s++)
        alone(^{
            volatile int kept = 77 + s;
            c->onAutorelease = raise;
            @try { kSites[s].call(c, objc_autoreleaseReturnValue, objc_claimAutoreleasedReturnValue); printf("-autorelease not sent"); }
            @catch (NSException *e) { printf("-autorelease throws: %s", e.name.UTF8String); }
            c->onAutorelease = nil;
            printf(" %d %ld\n", kept, count(c));
        });
    alone(^{
        site_8m(c, objc_autoreleaseReturnValue, nothing);
        c->onAutorelease = raise;
        @try { site_4(g_a, objc_autoreleaseReturnValue, nothing); printf("the pending one's -autorelease not sent"); }
        @catch (NSException *e) { printf("the pending one's -autorelease throws: %s", e.name.UTF8String); }
        printf(" %ld %s\n", count(c), vars());
        c->onAutorelease = nil;
        for (int s = 0; s < 5; s++) {  // the hand-over stays off
            objc_retain(g_a);
            kSites[s].call(g_a, objc_autoreleaseReturnValue, objc_claimAutoreleasedReturnValue);
            printf("off: %+ld %s\n", count(g_a) - 3, vars());
        }
    });
    printf("after it: %ld %+ld\n", count(c), count(g_a) - 3);
    while (count(g_a) > 3) objc_release(g_a);
    // it is also off while a pending object goes to the pool: a producer inside that -autorelease
    alone(^{
        c->onAutorelease = ^{
            printf("inside: %s", vars());
            objc_retain(g_a);
            site_4(g_a, objc_autoreleaseReturnValue, objc_claimAutoreleasedReturnValue);
            printf(" %+ld %s\n", count(g_a) - 3, vars());
        };
        c->n++;
        site_8m(c, objc_retainAutoreleaseReturnValue, nothing);
        site_4(nil, objc_autoreleaseReturnValue, nothing);
        c->onAutorelease = nil;
        printf("behind it: %ld %+ld %s\n", count(c), count(g_a) - 3, vars());
    });
    printf("popped: %ld %+ld\n", count(c), count(g_a) - 3);
    // +initialize inside the producer: throws; runs producers itself
    alone(^{
        const id t = class_createInstance(objc_getClass("Throws"), 0);
        _objc_rootRetain(t);
        for (int i = 0; i < 2; i++)
            @try { site_4(t, objc_autoreleaseReturnValue, objc_claimAutoreleasedReturnValue); printf("+initialize: no exception %s\n", vars()); }
            @catch (NSException *e) { printf("+initialize throws: %s %s\n", e.name.UTF8String, vars()); }
    });
    const int d = g_dealloc;
    g_a = class_createInstance(objc_getClass("Nested"), 0);
    _objc_rootRetain(g_a), _objc_rootRetain(g_a);
    alone(^{
        site_4(g_a, objc_autoreleaseReturnValue, objc_claimAutoreleasedReturnValue);
        printf("+initialize with producers: %d %+ld %s", g_init, count(g_a) - 3, vars());
    });
    printf(" %+ld %d\n", count(g_a) - 3, g_dealloc - d);
}

static void *pend(void *with_pool)
{
    void *pool = with_pool ? objc_autoreleasePoolPush() : NULL;
    for (int i = 0; i < 3; i++) site_4([Plain new], objc_autoreleaseReturnValue, i < 2 ? nothing : objc_claimAutoreleasedReturnValue);
    site_4([Plain new], objc_autoreleaseReturnValue, nothing);  // pending when the thread ends
    (void)pool;
    return NULL;
}
static void threads(void)
{
    for (long p = 0; p < 2; p++) {
        const int d = g_dealloc;
        pthread_t t;
        pthread_create(&t, NULL, pend, (void *)p), pthread_join(t, NULL);
        printf("thread that ends with a pending object, %s pool: %d freed\n", p ? "in a" : "no", g_dealloc - d);
    }
}

static void pools(void)
{
    // a pool pushed or popped between the two halves of a hand-over
    void *outer = objc_autoreleasePoolPush();
    g_a = [Plain new], objc_retain(g_a), objc_retain(g_a);
    site_4(g_a, objc_autoreleaseReturnValue, nothing);
    printf("pending %s", vars());
    void *in = objc_autoreleasePoolPush();
    printf(", push %s", vars());
    site_4(g_a, objc_retainAutoreleaseReturnValue, nothing);
    objc_autoreleasePoolPop(in);
    printf(", pop %s %+ld", vars(), count(g_a) - 3);
    objc_autoreleasePoolPop(outer);
    printf(", pop %+ld\n", count(g_a) - 3);
    // many pages, nested, each object once and again; what a pop frees
    int d = g_dealloc;
    outer = objc_autoreleasePoolPush();
    void *p[40];
    for (int i = 0; i < 40; i++) {
        p[i] = objc_autoreleasePoolPush();
        for (int j = 0; j < 700; j++) {
            Plain *o = [Plain new];
            if (j % 3 == 0) objc_autorelease(o);
            else if (j % 3 == 1) site_4(o, objc_autoreleaseReturnValue, nothing);
            else objc_retain(o), objc_autorelease(o), objc_autorelease(o);
        }
    }
    for (int i = 39; i >= 0; i -= 13) objc_autoreleasePoolPop(p[i]), printf("pool %d: %d ", i, g_dealloc - d);
    objc_autoreleasePoolPop(outer);
    printf("all: %d\n", g_dealloc - d);
}

static int g_shared;
static void *syncer(void *objs)
{
    id const *o = objs;
    for (int i = 0; i < 20000; i++) {
        id x = o[i % 3 ? 0 : 1];
        @synchronized(o[2]) { @synchronized(x) { @synchronized(o[2]) { g_shared++; } } }
    }
    return NULL;
}
static void synchronized(void)
{
    id o[3] = {[Plain new], [Plain new], [Plain new]};
    printf("sync: %d %d", objc_sync_exit(o[0]) != 0, objc_sync_enter(o[0]));
    printf(" %d %d %d %d\n", objc_sync_enter(o[0]), objc_sync_exit(o[0]), objc_sync_exit(o[0]), objc_sync_exit(o[0]) != 0);
    pthread_t t[6];
    for (int i = 0; i < 6; i++) pthread_create(t + i, NULL, syncer, o);
    for (int i = 0; i < 6; i++) pthread_join(t[i], NULL);
    printf("sync, 6 threads: %d\n", g_shared);
}

// Any order of any of it, always the same one: what every pop leaves, in one hash
static void *any(void *seed)
{
    uint32_t x = (uint32_t)(uintptr_t)seed;
    uint64_t h = 0xcbf29ce484222325;
    id o[6] = {[Plain new], [Plain new], [Custom new], [Custom new], [NSNumber numberWithInt:getpid() + 1000], nil};
    static const Fn prod[] = {objc_autoreleaseReturnValue, objc_retainAutoreleaseReturnValue, nothing};
    static const Fn cons[] = {objc_claimAutoreleasedReturnValue, objc_retainAutoreleasedReturnValue, nothing, objc_claimAutoreleasedReturnValue};
    void *pool[8];
    int depth = 0;
#define R(n) (x = x * 1664525 + 1013904223, (x >> 16) % (n))
    for (int i = 0; i < 200000; i++) {
        const int k = R(6), what = R(16);
        if (what < 12) {
            const int p = R(3), c = R(4), s = R(5);
            if (p != 1 && o[k]) objc_retain(o[k]);  // gives away one retain
            if (p == 2) objc_autorelease(o[k]);
            kSites[s].call(o[k], prod[p], cons[c]);
            if (cons[c] != nothing) objc_release(o[k]);  // the consumer's
        } else if (what < 14 && depth < 8) {
            pool[depth++] = objc_autoreleasePoolPush();
        } else if (depth) {
            depth -= R(depth) + 1;
            objc_autoreleasePoolPop(pool[depth]);
            for (int j = 0; j < 4; j++) h = (h ^ (uint64_t)count(o[j])) * 0x100000001b3;
        }
    }
    if (depth) objc_autoreleasePoolPop(pool[0]);
    return (void *)(uintptr_t)(h ^ (uint64_t)count(o[0]) ^ (uint64_t)count(o[1]) << 16 ^ (uint64_t)count(o[2]) << 32 ^ (uint64_t)count(o[3]) << 48);
}

int main(void)
{
    setvbuf(stdout, NULL, _IOLBF, 0);
    paths();
    exceptions();
    threads();
    pools();
    synchronized();
    for (uintptr_t s = 1; s <= 4; s++) {
        pthread_t t;
        void *r;
        pthread_create(&t, NULL, any, (void *)s), pthread_join(t, &r);
        printf("any order %lu: %016lx\n", s, (uintptr_t)r);
    }
    fflush(stdout);
    const pid_t pid = fork();
    if (!pid) {  // libobjc resets some of the variables in a child
        const int d = g_dealloc;
        void *pool = objc_autoreleasePoolPush();
        site_4([Plain new], objc_autoreleaseReturnValue, nothing);
        objc_autoreleasePoolPop(pool);
        _exit(g_dealloc - d);
    }
    int st = -1;
    waitpid(pid, &st, 0);
    printf("forked child: %d freed\n", WIFEXITED(st) ? WEXITSTATUS(st) : -1);
    return 0;
}
