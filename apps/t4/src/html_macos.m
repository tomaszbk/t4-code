#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>

typedef void (*t4_html_altura_cb)(const char *id_c, float alto);

/// Proxy débil para `WKScriptMessageHandler` (evita ciclos de retención con `WKUserContentController`).
@interface T4HtmlMsgProxy : NSObject <WKScriptMessageHandler>
@property (nonatomic, weak) id<WKScriptMessageHandler> destino;
@end

@implementation T4HtmlMsgProxy
- (void)userContentController:(WKUserContentController *)controller
      didReceiveScriptMessage:(WKScriptMessage *)message {
    [self.destino userContentController:controller didReceiveScriptMessage:message];
}
@end

/// `WKWebView` transparente embebido en el chat con passthrough inteligente de scroll vertical
/// para que scrollear la conversación sobre un `html_render` nunca se trabe.
@interface T4InlineWebView : WKWebView <WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler>
@property (nonatomic, copy) NSString *renderId;
@property (nonatomic, copy) NSString *urlInicial;
@property (nonatomic, assign) t4_html_altura_cb alturaCb;
@property (nonatomic, assign) BOOL puedeScrollearY;
@property (nonatomic, assign) BOOL enTope;
@property (nonatomic, assign) BOOL enFondo;
@end

static NSString *const T4_SCRIPT_MEDIR = @""
"(function(){"
"  if(window.__t4HtmlHook) return; window.__t4HtmlHook = true;"
"  var lastH = 0, lastS = '';"
"  function report(){"
"    var d = document.documentElement, b = document.body;"
"    var sh = Math.max(d ? d.scrollHeight : 0, b ? b.scrollHeight : 0);"
"    var ch = window.innerHeight || (d ? d.clientHeight : 0);"
"    var sy = window.scrollY || (d ? d.scrollTop : 0) || (b ? b.scrollTop : 0) || 0;"
"    var canY = sh > ch + 2;"
"    var atTop = sy <= 1;"
"    var atBot = sy + ch >= sh - 2;"
"    if(sh >= 40 && Math.abs(sh - lastH) >= 2){"
"      lastH = sh;"
"      try{ window.webkit.messageHandlers.t4Html.postMessage({type:'height', height: sh}); }catch(_){}"
"    }"
"    var s = (canY?1:0)+','+(atTop?1:0)+','+(atBot?1:0);"
"    if(s !== lastS){"
"      lastS = s;"
"      try{ window.webkit.messageHandlers.t4Html.postMessage({type:'scroll', canY: canY, atTop: atTop, atBot: atBot}); }catch(_){}"
"    }"
"  }"
"  if(document.readyState === 'loading'){ document.addEventListener('DOMContentLoaded', report); }"
"  window.addEventListener('load', function(){ report(); setTimeout(report, 120); setTimeout(report, 400); });"
"  window.addEventListener('resize', report);"
"  window.addEventListener('scroll', report, {passive: true});"
"  if(window.ResizeObserver){"
"    var ro = new ResizeObserver(report);"
"    if(document.documentElement) ro.observe(document.documentElement);"
"    var hookBody = function(){ if(document.body) ro.observe(document.body); };"
"    if(document.body) hookBody(); else document.addEventListener('DOMContentLoaded', hookBody);"
"  }"
"  report();"
"})();";

@implementation T4InlineWebView

- (void)scrollWheel:(NSEvent *)event {
    CGFloat dy = event.scrollingDeltaY;
    BOOL vertical = fabs(dy) >= fabs(event.scrollingDeltaX);
    BOOL pasar = !self.puedeScrollearY
        || (vertical && dy > 0 && self.enTope)
        || (vertical && dy < 0 && self.enFondo);
    if (pasar && vertical) {
        NSView *raiz = self.window.contentView;
        if (raiz && raiz != self) {
            [raiz scrollWheel:event];
            return;
        }
    }
    [super scrollWheel:event];
}

- (void)userContentController:(WKUserContentController *)controller
      didReceiveScriptMessage:(WKScriptMessage *)message {
    if (![message.body isKindOfClass:[NSDictionary class]]) return;
    NSDictionary *d = (NSDictionary *)message.body;
    NSString *tipo = d[@"type"];
    if ([tipo isEqualToString:@"height"]) {
        NSNumber *h = d[@"height"];
        if ([h isKindOfClass:[NSNumber class]] && self.alturaCb && self.renderId) {
            float val = [h floatValue];
            if (val >= 40.0f && val <= 2000.0f) {
                self.alturaCb(self.renderId.UTF8String, val);
            }
        }
    } else if ([tipo isEqualToString:@"scroll"]) {
        self.puedeScrollearY = [d[@"canY"] boolValue];
        self.enTope = [d[@"atTop"] boolValue];
        self.enFondo = [d[@"atBot"] boolValue];
    }
}

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationAction:(WKNavigationAction *)action
    decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
    NSURL *url = action.request.URL;
    if (action.navigationType == WKNavigationTypeLinkActivated && url) {
        NSString *esquema = url.scheme.lowercaseString;
        if ([esquema isEqualToString:@"http"] || [esquema isEqualToString:@"https"]) {
            [[NSWorkspace sharedWorkspace] openURL:url];
            decisionHandler(WKNavigationActionPolicyCancel);
            return;
        }
    }
    decisionHandler(WKNavigationActionPolicyAllow);
}

- (WKWebView *)webView:(WKWebView *)webView
    createWebViewWithConfiguration:(WKWebViewConfiguration *)configuration
               forNavigationAction:(WKNavigationAction *)action
                    windowFeatures:(WKWindowFeatures *)windowFeatures {
    NSURL *url = action.request.URL;
    if (url) {
        NSString *esquema = url.scheme.lowercaseString;
        if ([esquema isEqualToString:@"http"] || [esquema isEqualToString:@"https"]) {
            [[NSWorkspace sharedWorkspace] openURL:url];
        }
    }
    return nil;
}

@end

static T4InlineWebView *t4_buscar_inline(NSView *container) {
    for (NSView *sub in container.subviews) {
        if ([sub isKindOfClass:[T4InlineWebView class]]) {
            return (T4InlineWebView *)sub;
        }
    }
    return nil;
}

void t4_macos_montar_html(
    void *container_ptr,
    const char *id_c,
    const char *url_c,
    t4_html_altura_cb cb
) {
    if (!container_ptr || !id_c || !url_c) return;
    NSView *container = (__bridge NSView *)container_ptr;
    NSString *renderId = [NSString stringWithUTF8String:id_c];
    NSString *urlStr = [NSString stringWithUTF8String:url_c];
    if (!renderId || !urlStr) return;
    NSURL *url = [NSURL URLWithString:urlStr];
    if (!url) return;

    T4InlineWebView *existente = t4_buscar_inline(container);
    if (existente) {
        existente.alturaCb = cb;
        if (![existente.urlInicial isEqualToString:urlStr]) {
            existente.urlInicial = urlStr;
            [existente loadRequest:[NSURLRequest requestWithURL:url]];
        }
        return;
    }

    WKUserContentController *ucc = [WKUserContentController new];
    WKUserScript *script = [[WKUserScript alloc]
        initWithSource:T4_SCRIPT_MEDIR
         injectionTime:WKUserScriptInjectionTimeAtDocumentEnd
      forMainFrameOnly:YES];
    [ucc addUserScript:script];

    WKWebViewConfiguration *conf = [WKWebViewConfiguration new];
    conf.userContentController = ucc;

    T4InlineWebView *web = [[T4InlineWebView alloc] initWithFrame:container.bounds
                                                    configuration:conf];
    web.renderId = renderId;
    web.urlInicial = urlStr;
    web.alturaCb = cb;
    web.puedeScrollearY = NO;
    web.enTope = YES;
    web.enFondo = YES;
    web.navigationDelegate = web;
    web.UIDelegate = web;
    web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;

    T4HtmlMsgProxy *proxy = [T4HtmlMsgProxy new];
    proxy.destino = web;
    [ucc addScriptMessageHandler:proxy name:@"t4Html"];

    @try {
        [web setValue:@NO forKey:@"drawsBackground"];
    } @catch (__unused NSException *e) {
    }

    [container addSubview:web];
    [web loadRequest:[NSURLRequest requestWithURL:url]];
}

void t4_macos_desmontar_html(void *container_ptr) {
    if (!container_ptr) return;
    NSView *container = (__bridge NSView *)container_ptr;
    T4InlineWebView *web = t4_buscar_inline(container);
    if (!web) return;
    [web.configuration.userContentController removeScriptMessageHandlerForName:@"t4Html"];
    web.navigationDelegate = nil;
    web.UIDelegate = nil;
    web.alturaCb = NULL;
    [web stopLoading];
    [web removeFromSuperview];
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
        NSRect rect = NSMakeRect(0, 0, 960, 720);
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
