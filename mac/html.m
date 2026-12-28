// WebKit no conoce la dirección de T3. Cada documento tiene un origen de un solo uso,
// almacenamiento efímero y una política que deja correr sus scripts, sin red ni archivos.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

static NSString *const politica =
    @"sandbox allow-scripts; default-src 'none'; base-uri 'none'; form-action 'none'; "
     "script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; "
     "media-src data: blob:; font-src data:; frame-src 'none'; connect-src 'none'; worker-src 'none'";

@interface T4Documento : NSObject <WKURLSchemeHandler>
@property(nonatomic) NSURL *url;
@property(nonatomic) NSData *datos;
@end

@implementation T4Documento
- (void)webView:(WKWebView *)web startURLSchemeTask:(id<WKURLSchemeTask>)tarea {
    if (!self.datos || ![tarea.request.URL isEqual:self.url]) {
        [tarea didFailWithError:[NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorNoPermissionsToReadFile userInfo:nil]];
        return;
    }
    NSDictionary *campos = @{@"Content-Type": @"text/html; charset=utf-8", @"Content-Security-Policy": politica,
                             @"Referrer-Policy": @"no-referrer", @"Cache-Control": @"no-store"};
    [tarea didReceiveResponse:[[NSHTTPURLResponse alloc] initWithURL:self.url statusCode:200 HTTPVersion:@"HTTP/1.1" headerFields:campos]];
    [tarea didReceiveData:self.datos];
    self.datos = nil;
    [tarea didFinish];
}
- (void)webView:(WKWebView *)web stopURLSchemeTask:(id<WKURLSchemeTask>)tarea {}
@end

@interface T4MarcoHtml : NSView <WKNavigationDelegate, WKUIDelegate>
@property(nonatomic) WKWebView *web;
@property(nonatomic) NSURL *url;
@property(nonatomic) BOOL inicio, fallo;
@property(nonatomic) CGFloat rueda;
@end

@implementation T4MarcoHtml

- (BOOL)isFlipped { return YES; }

// La parte recortada de WebKit no debe recibir clics destinados a otros controles.
- (NSView *)hitTest:(NSPoint)p {
    if (!NSPointInRect([self convertPoint:p fromView:self.superview], self.bounds)) return nil;
    return [super hitTest:p];
}

- (instancetype)initConDatos:(NSData *)datos {
    self = [super initWithFrame:NSZeroRect];
    if (!self) return nil;
    self.hidden = YES;
    self.wantsLayer = YES;
    self.layer.masksToBounds = YES;
    T4Documento *fuente = [T4Documento new];
    self.url = [NSURL URLWithString:[NSString stringWithFormat:@"t4-html://%@/preview.html", NSUUID.UUID.UUIDString]];
    fuente.url = self.url;
    fuente.datos = datos;
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = [WKWebsiteDataStore nonPersistentDataStore];
    config.preferences.javaScriptCanOpenWindowsAutomatically = NO;
    config.mediaTypesRequiringUserActionForPlayback = WKAudiovisualMediaTypeAll;
    [config setURLSchemeHandler:fuente forURLScheme:@"t4-html"];
    self.web = [[WKWebView alloc] initWithFrame:NSZeroRect configuration:config];
    self.web.navigationDelegate = self;
    self.web.UIDelegate = self;
    // Un archivo que se suelta encima es para el mensaje.
    [self.web unregisterDraggedTypes];
    [self addSubview:self.web];
    return self;
}

- (void)acomodar:(NSDictionary *)m sobre:(NSView *)metal {
    CGFloat x = [m[@"x"] doubleValue], y = [m[@"y"] doubleValue];
    CGFloat w = [m[@"w"] doubleValue], h = [m[@"h"] doubleValue];
    CGFloat arriba = [m[@"arriba"] doubleValue], abajo = [m[@"abajo"] doubleValue];
    if (!metal || w < 1 || h < 1 || abajo <= arriba || self.fallo) {
        self.hidden = YES;
        self.rueda = 0;
        if ([self.window.firstResponder isKindOfClass:NSView.class] && [(NSView *)self.window.firstResponder isDescendantOf:self])
            [self.window makeFirstResponder:metal];
        return;
    }
    // Un hermano encima de Metal deja que Blood reparta los clics y el teclado entre ambas vistas.
    if (self.superview != metal.superview) [metal.superview addSubview:self positioned:NSWindowAbove relativeTo:metal];
    self.frame = [metal convertRect:NSMakeRect(x, arriba, w, abajo - arriba) toView:self.superview];
    self.web.frame = NSMakeRect(0, y - arriba, w, h);
    self.web.appearance = [NSAppearance appearanceNamed:[m[@"oscuro"] boolValue] ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    self.hidden = NO;
    if (!self.inicio) {
        self.inicio = YES;
        [self.web loadRequest:[NSURLRequest requestWithURL:self.url]];
    }
}

- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)accion
        decisionHandler:(void (^)(WKNavigationActionPolicy))resolver {
    // El único destino, incluso en un formulario o una ventana emergente, es el propio documento.
    NSString *destino = accion.request.URL.absoluteString;
    BOOL propio = [destino isEqual:self.url.absoluteString] || [destino hasPrefix:[self.url.absoluteString stringByAppendingString:@"#"]];
    resolver(accion.targetFrame.isMainFrame && propio && !accion.shouldPerformDownload ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)web runOpenPanelWithParameters:(WKOpenPanelParameters *)opciones
        initiatedByFrame:(WKFrameInfo *)marco completionHandler:(void (^)(NSArray<NSURL *> *))resolver { resolver(nil); }

- (void)webView:(WKWebView *)web requestMediaCapturePermissionForOrigin:(WKSecurityOrigin *)origen
        initiatedByFrame:(WKFrameInfo *)marco type:(WKMediaCaptureType)tipo decisionHandler:(void (^)(WKPermissionDecision))resolver {
    resolver(WKPermissionDecisionDeny);
}

- (void)webViewWebContentProcessDidTerminate:(WKWebView *)web { self.fallo = YES; }
- (void)webView:(WKWebView *)web didFailNavigation:(WKNavigation *)nav withError:(NSError *)error {
    if (error.code != NSURLErrorCancelled) self.fallo = YES;
}
- (void)webView:(WKWebView *)web didFailProvisionalNavigation:(WKNavigation *)nav withError:(NSError *)error {
    if (error.code != NSURLErrorCancelled) self.fallo = YES;
}

// El host de Blood no maneja scrollWheel: en su NSView. Le devolvemos en la vuelta
// siguiente lo que no entró en la página o en un panel desplazable bajo el puntero.
// Se evalúa en un mundo aislado de WebKit, sin instalar funciones nativas en JavaScript.
- (void)desplazar:(CGFloat)dy punto:(NSPoint)p {
    if (dy == 0) return;
    NSString *script =
        @"let n=document.elementFromPoint(x,y), root=document.scrollingElement;"
         "while(n && n!==root){"
         " if(n.scrollHeight>n.clientHeight && /^(auto|scroll|overlay)$/.test(getComputedStyle(n).overflowY)){"
         "  let a=n.scrollTop;n.scrollTop=a+d;d-=n.scrollTop-a;}"
         " n=n.parentElement;}"
         "if(root){let a=root.scrollTop;root.scrollTop=a+d;d-=root.scrollTop-a;}return d;";
    __weak T4MarcoHtml *marco = self;
    [self.web callAsyncJavaScript:script arguments:@{@"x": @(p.x), @"y": @(p.y), @"d": @(dy)}
        inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld completionHandler:^(id resultado, NSError *error) {
            T4MarcoHtml *m = marco;
            if (!m || m.hidden) return;
            CGFloat resto = !error && [resultado isKindOfClass:NSNumber.class] ? [resultado doubleValue] : dy;
            if (isfinite(resto)) m.rueda += dy > 0 ? MIN(MAX(resto, 0), dy) : MAX(MIN(resto, 0), dy);
        }];
}
@end

static NSMutableDictionary<NSNumber *, T4MarcoHtml *> *vistas;
static id oyente;

// Blood ubica su vista justo debajo de los controles nativos y encima del fondo de la ventana.
static NSView *metal_del_chat(void) {
    for (NSWindow *ventana in NSApp.windows) {
        for (NSView *v in ventana.contentView.subviews) if ([v isKindOfClass:NSClassFromString(@"UiMetalView")]) return v;
    }
    return nil;
}

static NSEvent *desplazar_chat(NSEvent *e) {
    if (fabs(e.scrollingDeltaX) > fabs(e.scrollingDeltaY) || e.modifierFlags & NSEventModifierFlagCommand) return e;
    for (T4MarcoHtml *m in vistas.allValues) {
        if (m.hidden || m.window != e.window || !NSPointInRect([m convertPoint:e.locationInWindow fromView:nil], m.bounds)) continue;
        NSPoint p = [m.web convertPoint:e.locationInWindow fromView:nil];
        if (!m.web.isFlipped) p.y = m.web.bounds.size.height - p.y;
        [m desplazar:-e.scrollingDeltaY * (e.hasPreciseScrollingDeltas ? 1.0 : 40.0) punto:p];
        return nil;
    }
    return e;
}

int32_t t4_mac_html_disponible(void) { return 1; }
// WKWebView se compone directamente sobre la ventana.
uint64_t t4_mac_html_medida(void) { return 0; }
uint64_t t4_mac_html_pixeles(uint8_t *p, uint64_t n) { (void)p; (void)n; return 0; }

void t4_mac_html_documento(const uint8_t *p, uint64_t n) {
    @autoreleasepool {
        const uint8_t *salto = memchr(p, '\n', n);
        if (!salto || salto == p || salto - p > 20) return;
        NSString *texto = [[NSString alloc] initWithBytes:p length:salto - p encoding:NSASCIIStringEncoding];
        NSNumber *clave = @(texto.longLongValue);
        if (!vistas) vistas = [NSMutableDictionary new];
        vistas[clave] = [[T4MarcoHtml alloc] initConDatos:[NSData dataWithBytes:salto + 1 length:n - (salto - p) - 1]];
    }
}

void t4_mac_html_plano(const uint8_t *p, uint64_t n) {
    @autoreleasepool {
        NSArray *plano = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:p length:n] options:0 error:nil];
        NSView *metal = metal_del_chat();
        NSMutableSet *sobran = [NSMutableSet setWithArray:vistas.allKeys ?: @[]];
        for (NSDictionary *m in plano) {
            T4MarcoHtml *vista = vistas[m[@"clave"]];
            if (!metal) vista.fallo = YES;
            [vista acomodar:m sobre:metal];
            [sobran removeObject:m[@"clave"]];
        }
        for (NSNumber *clave in sobran) {
            T4MarcoHtml *vista = vistas[clave];
            [vista.web stopLoading];
            [vista removeFromSuperview];
            [vistas removeObjectForKey:clave];
        }
        if (vistas.count && !oyente) oyente = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskScrollWheel handler:^NSEvent *(NSEvent *e) { return desplazar_chat(e); }];
        if (!vistas.count && oyente) { [NSEvent removeMonitor:oyente]; oyente = nil; }
    }
}

float t4_mac_html_rueda(void) {
    CGFloat dy = 0;
    for (NSNumber *clave in vistas) {
        T4MarcoHtml *m = vistas[clave];
        dy += m.rueda;
        m.rueda = 0;
    }
    return (float)dy;
}

uint64_t t4_mac_html_fallo(void) {
    for (NSNumber *clave in vistas) if (vistas[clave].fallo) return clave.unsignedLongLongValue;
    return 0;
}
