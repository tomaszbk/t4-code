#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>

typedef void (*t4_html_cb)(uint64_t seq, const uint8_t *bytes, size_t len);

@interface T4HtmlCaptura : NSObject <WKNavigationDelegate>
@property (nonatomic, assign) uint64_t seq;
@property (nonatomic, assign) CGFloat ancho;
@property (nonatomic, assign) CGFloat alto;
@property (nonatomic, assign) CGFloat escala;
@property (nonatomic, assign) t4_html_cb callback;
@property (nonatomic, assign) BOOL terminado;
@property (nonatomic, strong) NSWindow *ventana;
@property (nonatomic, strong) WKWebView *web;
@end

static NSMutableSet<T4HtmlCaptura *> *t4_capturas_activas(void) {
    static NSMutableSet<T4HtmlCaptura *> *set = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        set = [NSMutableSet new];
    });
    return set;
}

@implementation T4HtmlCaptura

- (void)finalizarConDatos:(NSData *)png {
    if (self.terminado) return;
    self.terminado = YES;
    t4_html_cb cb = self.callback;
    uint64_t seq = self.seq;
    [self.web setNavigationDelegate:nil];
    [self.web stopLoading];
    [self.ventana close];
    self.web = nil;
    self.ventana = nil;
    [t4_capturas_activas() removeObject:self];
    if (cb) {
        if (png && png.length > 0) {
            cb(seq, (const uint8_t *)png.bytes, (size_t)png.length);
        } else {
            cb(seq, NULL, 0);
        }
    }
}

- (void)tomarFotoConAlto:(CGFloat)altoMedido {
    if (self.terminado || !self.web) return;
    CGFloat alto = MAX(80.0, MIN(1600.0, altoMedido));
    NSRect frame = NSMakeRect(0, 0, self.ancho, alto);
    [self.ventana setContentSize:frame.size];
    [self.web setFrame:frame];
    __weak typeof(self) weakSelf = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(80 * NSEC_PER_MSEC)),
                   dispatch_get_main_queue(), ^{
        T4HtmlCaptura *strong = weakSelf;
        if (!strong || strong.terminado || !strong.web) return;
        WKSnapshotConfiguration *cfg = [WKSnapshotConfiguration new];
        cfg.rect = NSMakeRect(0, 0, strong.ancho, alto);
        cfg.snapshotWidth = @(strong.ancho * strong.escala);
        [strong.web takeSnapshotWithConfiguration:cfg completionHandler:^(NSImage *img, NSError *err) {
            if (err || !img) {
                [strong finalizarConDatos:nil];
                return;
            }
            CGImageRef cg = [img CGImageForProposedRect:NULL context:nil hints:nil];
            if (!cg) {
                [strong finalizarConDatos:nil];
                return;
            }
            NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:cg];
            NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
            [strong finalizarConDatos:png];
        }];
    });
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(WKNavigation *)navigation {
    if (self.terminado) return;
    __weak typeof(self) weakSelf = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(250 * NSEC_PER_MSEC)),
                   dispatch_get_main_queue(), ^{
        T4HtmlCaptura *strong = weakSelf;
        if (!strong || strong.terminado || !strong.web) return;
        NSString *js = @"Math.max(document.documentElement.scrollHeight || 0, document.body ? document.body.scrollHeight : 0)";
        [strong.web evaluateJavaScript:js completionHandler:^(id res, NSError *err) {
            CGFloat h = strong.alto;
            if (!err && [res isKindOfClass:[NSNumber class]]) {
                CGFloat m = [(NSNumber *)res doubleValue];
                if (m >= 40.0) h = m;
            }
            [strong tomarFotoConAlto:h];
        }];
    });
}

- (void)webView:(WKWebView *)webView didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    [self finalizarConDatos:nil];
}

- (void)webView:(WKWebView *)webView didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    [self finalizarConDatos:nil];
}

@end

void t4_macos_capturar_html(
    uint64_t seq,
    const char *url_c,
    uint32_t ancho,
    uint32_t alto,
    float escala,
    t4_html_cb cb
) {
    if (!url_c || !cb) return;
    NSString *urlStr = [NSString stringWithUTF8String:url_c];
    if (!urlStr) {
        cb(seq, NULL, 0);
        return;
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        NSURL *url = [NSURL URLWithString:urlStr];
        if (!url) {
            cb(seq, NULL, 0);
            return;
        }
        T4HtmlCaptura *cap = [T4HtmlCaptura new];
        cap.seq = seq;
        cap.ancho = MAX(240.0, (CGFloat)ancho);
        cap.alto = MAX(80.0, MIN(1600.0, (CGFloat)alto));
        cap.escala = MAX(1.0, MIN(2.0, (CGFloat)escala));
        cap.callback = cb;

        NSRect rect = NSMakeRect(-20000, -20000, cap.ancho, cap.alto);
        NSWindow *win = [[NSWindow alloc]
            initWithContentRect:rect
                      styleMask:NSWindowStyleMaskBorderless
                        backing:NSBackingStoreBuffered
                          defer:NO];
        win.releasedWhenClosed = NO;
        win.alphaValue = 0.0;
        win.ignoresMouseEvents = YES;

        WKWebViewConfiguration *conf = [WKWebViewConfiguration new];
        WKWebView *web = [[WKWebView alloc] initWithFrame:NSMakeRect(0, 0, cap.ancho, cap.alto)
                                            configuration:conf];
        web.navigationDelegate = cap;
        @try {
            [web setValue:@NO forKey:@"drawsBackground"];
        } @catch (__unused NSException *e) {
        }
        win.contentView = web;
        [win orderBack:nil];

        cap.ventana = win;
        cap.web = web;
        [t4_capturas_activas() addObject:cap];
        [web loadRequest:[NSURLRequest requestWithURL:url]];

        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(12 * NSEC_PER_SEC)),
                       dispatch_get_main_queue(), ^{
            [cap finalizarConDatos:nil];
        });
    });
}

@interface T4HtmlVentana : NSObject <NSWindowDelegate>
@property (nonatomic, strong) NSWindow *ventana;
@end

static NSMutableSet<T4HtmlVentana *> *t4_ventanas_html(void) {
    static NSMutableSet<T4HtmlVentana *> *set = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        set = [NSMutableSet new];
    });
    return set;
}

@implementation T4HtmlVentana
- (void)windowWillClose:(NSNotification *)notification {
    [t4_ventanas_html() removeObject:self];
}
@end

void t4_macos_abrir_html(const char *titulo_c, const char *url_c) {
    if (!url_c) return;
    NSString *titulo = titulo_c ? [NSString stringWithUTF8String:titulo_c] : @"HTML preview";
    NSString *urlStr = [NSString stringWithUTF8String:url_c];
    if (!urlStr) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSURL *url = [NSURL URLWithString:urlStr];
        if (!url) return;
        NSRect rect = NSMakeRect(0, 0, 880, 680);
        NSWindow *win = [[NSWindow alloc]
            initWithContentRect:rect
                      styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                 NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable)
                        backing:NSBackingStoreBuffered
                          defer:NO];
        win.releasedWhenClosed = NO;
        win.title = titulo.length > 0 ? titulo : @"HTML preview";
        [win center];

        WKWebView *web = [[WKWebView alloc] initWithFrame:win.contentView.bounds
                                            configuration:[WKWebViewConfiguration new]];
        web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [win.contentView addSubview:web];

        T4HtmlVentana *holder = [T4HtmlVentana new];
        holder.ventana = win;
        win.delegate = holder;
        [t4_ventanas_html() addObject:holder];

        [web loadRequest:[NSURLRequest requestWithURL:url]];
        [win makeKeyAndOrderFront:nil];
    });
}
