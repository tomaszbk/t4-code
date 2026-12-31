// Pruebas sin permisos, capturas reales, paneles visibles ni acceso a dispositivos.
// Las compila y ejecuta native_darwin_test.go. Incluyen el fuente para poder inyectar
// el audio, las fuentes y las imágenes.
#import "../voz_darwin.m"
#import <objc/runtime.h>
#undef NDEBUG
#include <assert.h>

#pragma clang diagnostic ignored "-Wunguarded-availability-new"

static NSString *carpeta;
static NSInteger tomadas, ordenesFrente, focos;
static BOOL bloquearCaptura;
static CGDirectDisplayID pantallaFalsa;

static BOOL ordenar(NSDictionary *d) {
    NSData *datos = [NSJSONSerialization dataWithJSONObject:d options:0 error:NULL];
    return t4_mac_voz_orden(datos.bytes, datos.length);
}

static NSDictionary *siguiente(void) {
    uint8_t datos[65536];
    uint64_t n = t4_mac_voz_evento(datos, sizeof datos);
    if (!n) return nil;
    NSDictionary *d = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:datos length:n] options:0 error:NULL];
    assert([d[@"sesion"] isKindOfClass:NSString.class] && [d[@"ms"] isKindOfClass:NSNumber.class]);
    assert([d[@"ms"] longLongValue] >= 0);
    return d;
}

static NSDictionary *esperar(NSString *tipo) {
    NSDate *limite = [NSDate dateWithTimeIntervalSinceNow:2];
    NSDictionary *d;
    while (!(d = siguiente()) && limite.timeIntervalSinceNow > 0)
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
    if (![d[@"tipo"] isEqual:tipo]) NSLog(@"Se esperaba %@, llegó %@", tipo, d);
    assert([d[@"tipo"] isEqual:tipo]);
    return d;
}

static void probarFrases(void) {
    NSMutableArray *partes = [NSMutableArray array], *tiempos = [NSMutableArray array];
    T4Frases *c = [T4Frases new];
    c.frase = ^(NSData *pcm, int64_t desde) {
        assert(pcm.length && pcm.length <= 320000 && pcm.length % 2 == 0);
        [partes addObject:pcm];
        [tiempos addObject:@(desde)];
    };
    int16_t silencio[16000] = {0};
    int16_t tono[16000];
    for (int i = 0; i < 16000; i++) tono[i] = i % 2 ? -0x1234 : 0x1234;
    [c recibir:silencio cantidad:16000 desde:0];
    assert(!partes.count);
    [c recibir:tono cantidad:16000 desde:16000];
    [c recibir:silencio cantidad:16000 desde:32000];
    assert(partes.count == 1 && [tiempos[0] intValue] == 820);
    assert([partes[0] length] == (180 + 1000 + 160) * 32);
    const uint8_t *p = [partes[0] bytes];
    assert(p[180*32] == 0x34 && p[180*32+1] == 0x12);
    [c vaciar];
    assert(partes.count == 1);
    for (int i = 0; i < 20; i++) [c recibir:tono cantidad:16000 desde:48000 + 16000*i];
    [c recibir:tono cantidad:147 desde:368000];
    [c vaciar];
    assert(partes.count == 4 && [tiempos[1] intValue] == 3000 && [tiempos[2] intValue] == 13000);
    assert([partes[1] length] == 320000 && [partes[2] length] == 320000 && [partes[3] length] == 294);
    [c recibir:tono cantidad:1000 desde:400000];
    [c recibir:tono cantidad:1000 desde:560000];
    [c vaciar];
    assert(partes.count == 6 && [tiempos[4] intValue] == 25000 && [tiempos[5] intValue] == 35000);
}

static T4Trazo *trazo(T4Herramienta tipo) {
    T4Trazo *t = [T4Trazo new];
    t.tipo = tipo;
    t.puntos = [NSMutableArray arrayWithObjects:[NSValue valueWithPoint:NSMakePoint(3,3)],
        [NSValue valueWithPoint:NSMakePoint(38,16)], nil];
    return t;
}

static void llenar(T4Instante *foto, int64_t ms) {
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(NULL, 128, 96, 8, 0, rgb, (CGBitmapInfo)kCGImageAlphaNoneSkipLast);
    CGColorSpaceRelease(rgb);
    CGContextSetRGBFillColor(c, 0, 0.1, 0.2, 1);
    CGContextFillRect(c, CGRectMake(0,0,128,96));
    CGImageRef imagen = CGBitmapContextCreateImage(c);
    CGContextRelease(c);
    foto.cuadro = CFBridgingRelease(CGImageRetain(imagen));
    foto.jpeg = codificar(imagen, NO);
    foto.marco = CGRectMake(-800,100,64,48);
    foto.puntero = CGPointMake(-764,126);
    foto.ventana = 42;
    foto.ms = ms;
    CGImageRelease(imagen);
}

static void probarMonitores(void) {
    NSRect zona = NSMakeRect(-1440, 34, 1440, 788);
    NSSize minimo = NSMakeSize(820, 480);
    NSRect normal = NSMakeRect(-1320, 130, 920, 550);
    assert(NSEqualRects(t4_en_pantalla(normal, zona, minimo), normal));
    assert(NSEqualRects(t4_en_pantalla(normal, NSZeroRect, minimo), normal));
    assert(NSEqualRects(t4_en_pantalla(NSMakeRect(320, 40, 1900, 980), zona, minimo), zona));
    NSRect barra = NSMakeRect(1230, -360, 496, 180);
    NSRect vuelta = t4_en_pantalla(barra, zona, barra.size);
    assert(NSContainsRect(zona, vuelta) && NSEqualSizes(vuelta.size, barra.size));
    NSRect chica = NSMakeRect(0, 0, 720, 350);
    NSRect r = t4_en_pantalla(normal, chica, minimo);
    assert(NSMaxY(r) == NSMaxY(chica) && NSMinX(r) == 0 && NSEqualSizes(r.size, minimo));
}

static void probarFotos(void) {
    T4Historial *h = [T4Historial new];
    T4Instante *anterior = [T4Instante new], *nueva = [T4Instante new];
    llenar(anterior, 200);
    llenar(nueva, 500);
    [h agregar:anterior]; [h agregar:nueva];
    assert(![h en:199] && [h en:499] == anterior && [h en:500] == nueva && ![h en:1301]);
    nueva.hasta = 525;
    assert(![h en:526]);
    NSData *limpia = [anterior pngConTrazos:nil marcar:NO];
    assert(limpia.length > 8 && memcmp(limpia.bytes, "\x89PNG\r\n\x1a\n", 8) == 0);
    for (T4Herramienta t = T4Lapiz; t <= T4Caja; t++)
        assert(![limpia isEqual:[anterior pngConTrazos:@[trazo(t)] marcar:NO]]);
    T4Trazo *rojo = trazo(T4Caja), *azul = trazo(T4Caja);
    azul.color = 3;
    assert(![[anterior pngConTrazos:@[rojo] marcar:NO] isEqual:[anterior pngConTrazos:@[azul] marcar:NO]]);
    assert(![limpia isEqual:[anterior pngConTrazos:nil marcar:YES]]);
    anterior.puntero = CGPointZero;
    assert([limpia isEqual:[anterior pngConTrazos:nil marcar:YES]]);
    for (int i = 0; i < 150; i++) {
        T4Instante *foto = [T4Instante new];
        foto.ms = 1000 + 250*i;
        foto.jpeg = anterior.jpeg;
        [h agregar:foto];
    }
    assert(h.fotos.count <= 96 && ![h en:500]);
    T4Fuente *f = [T4Fuente new];
    f.monitor = CGRectMake(-2000,-30,2000,1200);
    f.zona = CGRectMake(-1900,10,1800,1000);
    SCStreamConfiguration *c = ajustes(f, f.zona);
    assert(c.width == 1600 && c.height < 1600 && CGRectEqualToRect(c.sourceRect, CGRectMake(100,40,1800,1000)));
    assert(!ajustes(f, f.monitor));
    f.zona = CGRectMake(-2200,10,1800,1000);
    assert(!ajustes(f, f.zona));
    f.ventana = 42;
    c = ajustes(f, f.monitor);
    assert(c.ignoreShadowsSingleWindow && c.ignoreGlobalClipSingleWindow && !c.includeChildWindows);
    assert(CGRectIsEmpty(c.sourceRect));
    assert(esGestor(@"Keychain Access", @"") && esGestor(@"", @"com.apple.Passwords"));
}

// Entrar por el mismo delegado que usa AVFoundation en producción. Ningún
// dispositivo ni AVCaptureSession participa en la creación del búfer.
static void inyectarAudio(T4Micro *mic) {
    int16_t pcm[1234];
    for (size_t i = 0; i < 1234; i++) pcm[i] = (i % 2) ? 700 : -700;
    AudioStreamBasicDescription formato = {
        .mSampleRate = 16000, .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
        .mBytesPerPacket = 2, .mFramesPerPacket = 1, .mBytesPerFrame = 2,
        .mChannelsPerFrame = 1, .mBitsPerChannel = 16
    };
    CMAudioFormatDescriptionRef descripcion = NULL;
    CMBlockBufferRef datos = NULL;
    CMSampleBufferRef buffer = NULL;
    assert(CMAudioFormatDescriptionCreate(NULL, &formato, 0, NULL, 0, NULL, NULL, &descripcion) == noErr);
    assert(CMBlockBufferCreateWithMemoryBlock(NULL, pcm, sizeof pcm, kCFAllocatorNull, NULL, 0, sizeof pcm, 0, &datos) == noErr);
    CMSampleTimingInfo tiempos = {CMTimeMake(1,16000), kCMTimeZero, kCMTimeInvalid};
    size_t tam = 2;
    assert(CMSampleBufferCreateReady(NULL, datos, descripcion, 1234, 1, &tiempos, 1, &tam, &buffer) == noErr);
    AVCaptureAudioDataOutput *salida = [AVCaptureAudioDataOutput new];
    [mic setValue:salida forKey:@"salida"];
    [mic prepararFrases];
    [mic captureOutput:salida didOutputSampleBuffer:buffer fromConnection:(AVCaptureConnection *)[NSObject new]];
    CFRelease(buffer);
    CFRelease(descripcion);
    // A la frecuencia del micrófono integrado del MacBook.
    formato.mSampleRate = 48000;
    tiempos.duration = CMTimeMake(1,48000);
    assert(CMAudioFormatDescriptionCreate(NULL, &formato, 0, NULL, 0, NULL, NULL, &descripcion) == noErr);
    assert(CMSampleBufferCreateReady(NULL, datos, descripcion, 1234, 1, &tiempos, 1, &tam, &buffer) == noErr);
    NSData *primera = [mic pcm16:buffer formato:descripcion];
    NSData *segunda = [mic pcm16:buffer formato:descripcion];
    assert(primera.length > 0 && segunda.length >= 820 && segunda.length <= 826);
    CFRelease(buffer);
    CFRelease(datos);
    CFRelease(descripcion);
}

static void prepararDobles(void) {
    // No se ordena ningún panel en pantalla. Se aborta si la prueba intenta tocar un dispositivo.
    class_addMethod(T4PanelVoz.class, @selector(orderFrontRegardless), imp_implementationWithBlock(^(id p) { (void)p; ordenesFrente++; }), "v@:");
    class_addMethod(T4PanelVoz.class, @selector(makeKeyWindow), imp_implementationWithBlock(^(id p) { (void)p; focos++; }), "v@:");
    method_setImplementation(class_getClassMethod(NSEvent.class, @selector(mouseLocation)),
        imp_implementationWithBlock(^NSPoint(id clase) { (void)clase; return NSMakePoint(-1e6, -1e6); }));
    method_setImplementation(class_getInstanceMethod(T4Micro.class, @selector(iniciar)),
        imp_implementationWithBlock(^(id mic) { (void)mic; abort(); }));
    method_setImplementation(class_getClassMethod(AVCaptureDevice.class, @selector(authorizationStatusForMediaType:)),
        imp_implementationWithBlock(^AVAuthorizationStatus(id clase, id tipo) { (void)clase; (void)tipo; abort(); }));
    method_setImplementation(class_getInstanceMethod(T4Voz.class, @selector(pedirFuentes:)),
        imp_implementationWithBlock(^(id voz, void (^listo)(id, NSError *)) { (void)voz; listo((id)NSNull.null, nil); }));
    method_setImplementation(class_getInstanceMethod(T4Voz.class, @selector(fuentes:)),
        imp_implementationWithBlock(^NSArray *(id voz, id contenido) {
            (void)voz; (void)contenido;
            T4Fuente *ventana = [T4Fuente new], *zona = [T4Fuente new], *entera = [T4Fuente new];
            ventana.ventana = 42; ventana.nombre = @"Synthetic";
            zona.pantalla = entera.pantalla = pantallaFalsa;
            zona.monitor = entera.monitor = entera.zona = CGDisplayBounds(pantallaFalsa);
            zona.nombre = @"Area · Fake"; entera.nombre = @"Fake";
            return @[zona, entera, ventana];
        }));
    method_setImplementation(class_getInstanceMethod(T4Voz.class, @selector(leer:en:)),
        imp_implementationWithBlock(^NSString *(T4Voz *voz, T4Fuente *f, T4Instante *foto) {
            tomadas++;
            if (bloquearCaptura) return @"Capture paused.";
            llenar(foto, voz.ms);
            foto.ventana = f.ventana;
            return nil;
        }));
}

static void girar(double segundos) {
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:segundos]];
}
static NSString *abrirSesion(NSString *sesion) {
    NSString *dir = [carpeta stringByAppendingPathComponent:sesion];
    assert(!mkdir(dir.fileSystemRepresentation, 0700));
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":sesion, @"sinMicro":@YES, @"carpeta":dir})));
    assert(actual && !siguiente());
    return dir;
}
static void usarVentana(void) {
    T4Fuente *f = [T4Fuente new];
    f.ventana = 42; f.nombre = @"Mock";
    [actual usar:f];
    assert([esperar(@"pantalla")[@"si"] boolValue]);
}
static NSEvent *raton(NSEventType tipo, CGFloat x, CGFloat y, NSEventModifierFlags teclas) {
    return [NSEvent mouseEventWithType:tipo location:NSMakePoint(x,y) modifierFlags:teclas timestamp:0
        windowNumber:0 context:nil eventNumber:0 clickCount:1 pressure:1];
}
static void arrastrar(NSEventModifierFlags teclas) {
    T4Lienzo *l = [actual valueForKey:@"lienzo"];
    [l mouseDown:raton(NSEventTypeLeftMouseDown, 4, 40, teclas)];
    [l mouseDragged:raton(NSEventTypeLeftMouseDragged, 20, 30, teclas)];
    [l mouseUp:raton(NSEventTypeLeftMouseUp, 50, 10, teclas)];
}
static NSArray<T4Trazo *> *trazos(void) { return [actual valueForKeyPath:@"lienzo.trazos"]; }
static void teclear(NSString *s) {
    [[actual valueForKey:@"lienzo"] keyDown:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
        timestamp:0 windowNumber:0 context:nil characters:s charactersIgnoringModifiers:s isARepeat:NO keyCode:0]];
}

static void probarContrato(void) {
    assert(t4_mac_voz_disponible());
    assert(!t4_mac_voz_orden(NULL, 0) && !t4_mac_voz_orden((const uint8_t *)"[1]", 3));
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"a-1", @"carpeta":@"relativa", @"sinMicro":@YES})));
    assert([esperar(@"fatal")[@"sesion"] isEqual:@"a-1"] && !actual);
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"../x", @"carpeta":carpeta})));
    esperar(@"fatal");
    // Una carpeta que otros pueden leer no sirve.
    NSString *abierta = [carpeta stringByAppendingPathComponent:@"abierta"];
    assert(!mkdir(abierta.fileSystemRepresentation, 0755) && !chmod(abierta.fileSystemRepresentation, 0755));
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"abierta", @"carpeta":abierta})));
    esperar(@"fatal");

    NSString *dir = abrirSesion(@"abc");
    assert((ordenar(@{@"tipo":@"estado", @"micro":@"Listening", @"agente":@"Note saved",
                     @"respuesta":@"Uno\nDos", @"notas":@3, @"oscuro":@NO})));
    assert([[actual valueForKeyPath:@"estadoMicro.stringValue"] isEqual:@"Microphone off"]);
    assert([[actual valueForKeyPath:@"agente.stringValue"] isEqual:@"Note saved"]);
    assert([[actual valueForKeyPath:@"respuesta.documentView.string"] isEqual:@"Uno\nDos"]);
    assert([[actual valueForKeyPath:@"notas.stringValue"] isEqual:@"3 notes"]);
    assert([[actual valueForKeyPath:@"barra.appearance.name"] isEqual:NSAppearanceNameAqua]);
    [actual setValue:@"  Texto · acá 👍 " forKeyPath:@"entrada.stringValue"];
    [actual anotar:nil];
    uint8_t byte;
    assert(!t4_mac_voz_evento(&byte, 1));
    assert([esperar(@"nota")[@"texto"] isEqual:@"Texto · acá 👍"]);
    assert((ordenar(@{@"tipo":@"pausa", @"si":@YES})));
    assert([esperar(@"pausa")[@"si"] boolValue]);
    assert((ordenar(@{@"tipo":@"pausa", @"si":@NO})));
    assert(![esperar(@"pausa")[@"si"] boolValue]);

    usarVentana();
    T4Instante *primera = [(NSArray *)[actual valueForKeyPath:@"historial.fotos"] lastObject];
    assert((ordenar(@{@"tipo":@"foto", @"pedido":@"p-1", @"ms":@(primera.ms)})));
    NSDictionary *foto = esperar(@"foto");
    struct stat info;
    assert([foto[@"pedido"] isEqual:@"p-1"] && [foto[@"tomada"] longLongValue] == primera.ms);
    assert(!stat([foto[@"ruta"] fileSystemRepresentation], &info) && (info.st_mode & 0777) == 0600);
    assert([[foto[@"ruta"] stringByDeletingLastPathComponent] isEqual:dir]);
    assert((ordenar(@{@"tipo":@"foto", @"pedido":@"p-1", @"ms":@(primera.ms)})));
    assert(!esperar(@"foto")[@"ruta"]);

    bloquearCaptura = YES;
    girar(0.4);
    assert(![esperar(@"pantalla")[@"si"] boolValue]);
    esperar(@"error");
    bloquearCaptura = NO;
    girar(0.4);
    assert([esperar(@"pantalla")[@"si"] boolValue]);

    inyectarAudio([actual valueForKey:@"micro"]);
    esperar(@"listoMicro");
    assert(ordenar(@{@"tipo":@"terminar"}));
    assert([esperar(@"pantalla")[@"alTerminar"] boolValue]);
    NSDictionary *audio = esperar(@"audio");
    NSData *pcm = [NSData dataWithContentsOfFile:audio[@"ruta"]];
    assert(pcm.length == 2468 && ((const int16_t *)pcm.bytes)[0] == -700 && ((const int16_t *)pcm.bytes)[1233] == 700);
    assert([audio[@"desde"] longLongValue] <= [audio[@"ms"] longLongValue]);
    esperar(@"fin");
    assert(ordenar(@{@"tipo":@"terminar"}) && !siguiente());
    assert(ordenar(@{@"tipo":@"cerrar"}) && !actual);

    abrirSesion(@"cancelada");
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"segunda", @"carpeta":dir})));
    assert([esperar(@"fatal")[@"sesion"] isEqual:@"segunda"]);
    [actual cancelar:nil];
    assert([esperar(@"cancelar")[@"sesion"] isEqual:@"cancelada"]);
    assert(ordenar(@{@"tipo":@"cerrar"}) && !siguiente());
}

// Dibujar y encuadrar sin elegir antes una fuente, con botones, teclas y modificadores.
static void probarDibujo(void) {
    abrirSesion(@"tinta");
    NSArray<NSButton *> *herramientas = [actual valueForKey:@"herramientas"];
    assert(herramientas.count == 3);
    for (NSButton *b in herramientas) assert(b.enabled && !b.hidden && b.image);
    assert(herramientas[1].tag == T4Caja && ![[actual valueForKey:@"deshacer"] isEnabled]);
    focos = 0;
    [actual dibujar:herramientas[1]];
    assert([esperar(@"pantalla")[@"si"] boolValue]);
    T4Lienzo *l = [actual valueForKey:@"lienzo"];
    NSPanel *tinta = [actual valueForKey:@"panelTinta"];
    assert(l.herramienta == T4Caja && herramientas[1].state == NSControlStateValueOn && focos == 1);
    assert(!tinta.ignoresMouseEvents && tinta.canBecomeKeyWindow && !tinta.canBecomeMainWindow);
    assert(tinta.styleMask & NSWindowStyleMaskNonactivatingPanel);
    l.frame = NSMakeRect(0,0,64,48);
    arrastrar(0);
    assert(trazos().count == 1 && trazos()[0].tipo == T4Caja && trazos()[0].puntos.count == 2);
    teclear(@"p");
    assert(l.herramienta == T4Lapiz);
    teclear(@"4");
    arrastrar(0);
    assert(trazos().count == 2 && trazos()[1].tipo == T4Lapiz && trazos()[1].color == 3 && trazos()[1].puntos.count > 2);
    arrastrar(NSEventModifierFlagShift);
    arrastrar(NSEventModifierFlagOption);
    assert(trazos()[2].tipo == T4Caja && trazos()[3].tipo == T4Flecha);
    [actual deshacer:nil];
    assert(trazos().count == 3 && [[actual valueForKey:@"borrar"] isEnabled]);
    teclear(@"\x7f");
    assert(!trazos().count && ![[actual valueForKey:@"borrar"] isEnabled] && !siguiente());
    teclear(@"r");
    arrastrar(0);
    NSDictionary *foto = esperar(@"foto");
    assert(foto[@"ruta"] && [foto[@"pedido"] isEqual:@""] && !trazos().count && l.herramienta == T4Caja);
    NSImage *png = [[NSImage alloc] initWithContentsOfFile:foto[@"ruta"]];
    assert(png.representations.firstObject.pixelsWide == 128);
    // Escape suelta la herramienta y guarda lo pendiente.
    arrastrar(0);
    teclear(@"\x1b");
    assert(esperar(@"foto")[@"ruta"] && !l.herramienta);
    // Terminar con un trazo reciente también lo guarda, y sigue siendo de la misma fuente.
    [actual dibujar:herramientas[0]];
    arrastrar(0);
    assert(ordenar(@{@"tipo":@"terminar"}));
    assert([esperar(@"pantalla")[@"alTerminar"] boolValue]);
    foto = esperar(@"foto");
    assert(foto[@"ruta"] && !foto[@"otraFuente"]);
    esperar(@"fin");
    assert(ordenar(@{@"tipo":@"cerrar"}));

    abrirSesion(@"foto");
    [actual fotografiar:nil];
    assert([esperar(@"pantalla")[@"si"] boolValue] && esperar(@"foto")[@"ruta"]);
    assert(ordenar(@{@"tipo":@"cerrar"}));

    abrirSesion(@"elegir");
    [actual compartir:nil];
    girar(0.02);
    assert([actual valueForKey:@"selector"]);
    NSButton *area = [NSButton new];
    area.tag = 0;
    [actual elegir:area];
    l = [actual valueForKey:@"lienzo"];
    assert(l.herramienta == T4Recorte && ![actual valueForKey:@"selector"]);
    l.recortar(CGRectMake(10.4, 20.2, 300, 200));
    assert([esperar(@"pantalla")[@"si"] boolValue]);
    CGRect zona = [(T4Fuente *)[actual valueForKey:@"fuente"] zona], monitor = CGDisplayBounds(pantallaFalsa);
    assert(CGRectEqualToRect(zona, CGRectMake(monitor.origin.x + 11, monitor.origin.y + 21, 299, 199)));
    assert(ordenar(@{@"tipo":@"cerrar"}));
}

// Go ordena y retira eventos desde sus propios hilos mientras main sigue atendiendo.
static void probarHilos(void) {
    NSString *dir = [carpeta stringByAppendingPathComponent:@"hilos"];
    assert(!mkdir(dir.fileSystemRepresentation, 0700));
    __block int notas = 0;
    __block BOOL termino = NO;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"hilos", @"sinMicro":@YES, @"carpeta":dir})));
        for (int i = 0; i < 200; i++) assert(ordenar(@{@"tipo":@"pausa", @"si":@(i % 2 == 0)}));
        assert(ordenar(@{@"tipo":@"terminar"}));
    });
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
        for (;;) {
            NSDictionary *d = siguiente();
            if (!d) { usleep(200); continue; }
            if ([d[@"tipo"] isEqual:@"pausa"]) assert([d[@"si"] boolValue] == (notas++ % 2 == 0));
            if ([d[@"tipo"] isEqual:@"fin"]) break;
        }
        dispatch_async(dispatch_get_main_queue(), ^{ termino = YES; });
    });
    for (int i = 0; i < 500 && !termino; i++) girar(0.01);
    assert(termino && notas == 200);
    assert(ordenar(@{@"tipo":@"cerrar"}));
}

static void comprobarVideo(NSString *nombre, int minimo) {
    NSDictionary *d = esperar(@"video");
    assert([d[@"mime"] isEqual:@"video/mp4"] && [d[@"duracionMs"] intValue] >= minimo);
    NSString *ruta = d[@"ruta"];
    assert([ruta.lastPathComponent isEqual:nombre]);
    struct stat info;
    assert(!stat(ruta.fileSystemRepresentation, &info) && (info.st_mode & 0777) == 0600 && info.st_size > 0);
    NSData *datos = [NSData dataWithContentsOfFile:ruta];
    for (NSString *marca in @[@"ftyp", @"moov", @"mdat", @"avc1"])
        assert([datos rangeOfData:[marca dataUsingEncoding:NSASCIIStringEncoding] options:0 range:NSMakeRange(0,datos.length)].location != NSNotFound);
    printf("OK · %s, H.264, %d ms, %ld bytes\n", nombre.UTF8String, [d[@"duracionMs"] intValue], (long)info.st_size);
}

static void probarVideo(void) {
    NSString *dir = abrirSesion(@"clips");
    NSButton *boton = [actual valueForKey:@"grabar"];
    assert(boton.enabled && [boton.toolTip isEqual:@"Record screen"]);
    T4Fuente *fuente = [T4Fuente new];
    fuente.ventana = 42;
    fuente.nombre = @"Synthetic";
    [actual setValue:@YES forKey:@"grabarAlCompartir"];
    [actual usar:fuente];
    assert([esperar(@"pantalla")[@"si"] boolValue]);
    assert([boton.toolTip isEqual:@"Stop recording"]);
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.55]];
    [actual grabar:nil];
    comprobarVideo(@"clip-1.mp4", 500);
    assert(boton.enabled && [boton.toolTip isEqual:@"Record screen"] && !siguiente());
    [actual fotografiar:nil];
    assert(esperar(@"foto")[@"ruta"]);
    [actual grabar:nil];
    assert(ordenar(@{@"tipo":@"terminar"}));
    assert([esperar(@"pantalla")[@"alTerminar"] boolValue]);
    comprobarVideo(@"clip-2.mp4", 100);
    esperar(@"fin");
    assert(ordenar(@{@"tipo":@"cerrar"}));

    dir = abrirSesion(@"cancelar");
    usarVentana();
    [actual grabar:nil];
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.3]];
    [actual cancelar:nil];
    esperar(@"cancelar");
    dispatch_sync([actual valueForKey:@"imagenes"], ^{});
    assert(!siguiente() && ![NSFileManager.defaultManager contentsOfDirectoryAtPath:dir error:NULL].count);
    assert(ordenar(@{@"tipo":@"cerrar"}));
}

// La vista se dibuja en memoria. Sirve para revisar la barra sin abrir una ventana.
static void retratar(NSString *destino) {
    abrirSesion(@"retrato");
    for (NSNumber *oscuro in @[@YES, @NO]) {
        assert((ordenar(@{@"tipo":@"estado", @"oscuro":oscuro, @"notas":@2, @"fotos":@1, @"agente":@"Note saved",
                          @"respuesta":@"Mové este botón acá y cambiá el color."})));
        NSWindow *barra = [actual valueForKey:@"barra"];
        NSView *v = barra.contentView;
        NSBitmapImageRep *rep = [v bitmapImageRepForCachingDisplayInRect:v.bounds];
        [barra.appearance performAsCurrentDrawingAppearance:^{
            [NSGraphicsContext saveGraphicsState];
            NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
            [[NSColor colorWithCGColor:v.layer.backgroundColor] setFill];
            NSRectFill(v.bounds);
            [NSGraphicsContext restoreGraphicsState];
            [v cacheDisplayInRect:v.bounds toBitmapImageRep:rep];
        }];
        NSString *ruta = [destino stringByAppendingPathComponent:oscuro.boolValue ? @"bar-dark.png" : @"bar-light.png"];
        assert([[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:ruta atomically:YES]);
    }
    assert(ordenar(@{@"tipo":@"cerrar"}));
}

int main(void) {
    @autoreleasepool {
        char directorio[] = "/tmp/t4-voz-test.XXXXXX";
        assert(mkdtemp(directorio));
        carpeta = [NSString stringWithUTF8String:directorio];
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        pantallaFalsa = [NSScreen.mainScreen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
        if (!pantallaFalsa) { puts("SKIP: no display session"); return 0; }
        prepararDobles();
        probarFrases();
        probarMonitores();
        probarFotos();
        probarContrato();
        probarDibujo();
        probarHilos();
        probarVideo();
        if (getenv("T4_BAR_PNG_DIR")) retratar(@(getenv("T4_BAR_PNG_DIR")));
        assert([NSFileManager.defaultManager removeItemAtPath:carpeta error:NULL]);
        puts("OK");
    }
    return 0;
}
