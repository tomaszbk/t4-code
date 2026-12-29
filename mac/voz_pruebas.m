// Pruebas sin permisos, capturas reales, paneles visibles ni acceso a dispositivos.
// Se compila solo este archivo para poder inyectar el audio y las imágenes de prueba.
#import "voz.m"
#import <objc/runtime.h>
#include <assert.h>

static NSString *carpeta;
static NSInteger tomadas;
static NSInteger ordenesFrente;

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
    assert(protegido(@"AXTextField", @"AXSecureTextField") && !protegido(@"AXButton", @""));
    assert(esGestor(@"Keychain Access", @"") && esGestor(@"", @"com.apple.Passwords"));
    assert(!arbolSeguro(nil) && !arbolSeguro(NSNull.null));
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
    class_addMethod(T4PanelVoz.class, @selector(orderFrontRegardless), imp_implementationWithBlock(^(id panel) { (void)panel; ordenesFrente++; }), "v@:");
    method_setImplementation(class_getInstanceMethod(T4Micro.class, @selector(iniciar)),
        imp_implementationWithBlock(^(id mic) { (void)mic; abort(); }));
    method_setImplementation(class_getClassMethod(AVCaptureDevice.class, @selector(authorizationStatusForMediaType:)),
        imp_implementationWithBlock(^AVAuthorizationStatus(id clase, id tipo) { (void)clase; (void)tipo; abort(); }));
    method_setImplementation(class_getInstanceMethod(T4Voz.class, @selector(leer:en:)),
        imp_implementationWithBlock(^NSString *(T4Voz *voz, T4Fuente *f, T4Instante *foto) {
            tomadas++;
            if (f.ventana == 7) return privado;
            llenar(foto, voz.ms);
            if (foto.guia) foto.png = [foto pngConTrazos:nil marcar:NO];
            foto.ventana = f.ventana;
            return nil;
        }));
}

static void probarAcople(void) {
    ordenesFrente = 0;
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"inline", @"sinMicro":@YES, @"dictado":@YES,
                      @"integrada":@YES, @"oscuro":@NO, @"titulo":@"Ejemplo privado",
                      @"carpeta":[carpeta stringByAppendingPathComponent:@"inline"]})));
    NSWindow *barra = [actual valueForKey:@"barra"];
    assert(!ordenesFrente && !barra.visible && NSHeight(barra.frame) == 40 && NSWidth(barra.frame) < 300);
    assert([barra.appearance.name isEqual:NSAppearanceNameAqua]);
    for (NSView *v in barra.contentView.subviews) {
        if ([v isKindOfClass:NSTextField.class]) assert(![((NSTextField *)v).stringValue containsString:@"Ejemplo privado"]);
        if ([v isKindOfClass:NSButton.class]) assert(!((NSButton *)v).bordered);
    }
    assert((ordenar(@{@"tipo":@"estado", @"integrada":@NO, @"oscuro":@YES, @"respuesta":@"dictado largo"})));
    assert(ordenesFrente == 1 && NSHeight(barra.frame) == 40);
    assert([barra.appearance.name isEqual:NSAppearanceNameDarkAqua]);
    assert((ordenar(@{@"tipo":@"estado", @"integrada":@YES})));
    assert(ordenesFrente == 1);
    assert(ordenar(@{@"tipo":@"cerrar"}));
}

static void probarContrato(void) {
    assert(!t4_mac_voz_orden(NULL, 0));
    esperar(@"error");
    assert(!ordenar(@{@"tipo":@"abrir", @"sesion":@"a-1", @"carpeta":@"relativa", @"sinMicro":@YES}));
    assert([esperar(@"fatal")[@"sesion"] isEqual:@"a-1"]);
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"abc", @"sinMicro":@YES, @"dictado":@NO,
                      @"titulo":@"Prueba", @"carpeta":[carpeta stringByAppendingPathComponent:@"abc"]})));
    assert(!siguiente());
    assert((ordenar(@{@"tipo":@"estado", @"micro":@"Listening", @"agente":@"Asking…",
                     @"respuesta":@"Uno\nDos", @"notas":@3, @"control":@NO})));
    assert([[actual valueForKeyPath:@"estadoMicro.stringValue"] isEqual:@"Microphone off"]);
    assert([[actual valueForKeyPath:@"agente.stringValue"] isEqual:@"Asking…"]);
    assert([[actual valueForKeyPath:@"respuesta.documentView.string"] isEqual:@"Uno\nDos"]);
    assert([[actual valueForKeyPath:@"notas.stringValue"] isEqual:@"3 notes"]);
    assert((ordenar(@{@"tipo":@"estado", @"notas":@3, @"fotos":@1})));
    assert([[actual valueForKeyPath:@"notas.stringValue"] isEqual:@"3 notes · 1 image"]);
    [actual setValue:@"  Texto · acá 👍 " forKeyPath:@"entrada.stringValue"];
    [actual anotar:nil];
    uint8_t byte;
    assert(!t4_mac_voz_evento(&byte, 1));
    assert([esperar(@"nota")[@"texto"] isEqual:@"Texto · acá 👍"]);
    assert((ordenar(@{@"tipo":@"pausa", @"si":@YES})));
    assert([esperar(@"pausa")[@"si"] boolValue]);
    assert((ordenar(@{@"tipo":@"pausa", @"si":@NO})));
    assert(![esperar(@"pausa")[@"si"] boolValue]);
    assert((ordenar(@{@"tipo":@"foto", @"pedido":@"ff-sin-ventana"})));
    NSDictionary *ausente = esperar(@"foto");
    assert(!ausente[@"ruta"] && ![ausente[@"ventana"] intValue] && tomadas == 0);
    T4Fuente *fuente = [T4Fuente new];
    fuente.ventana = 42; fuente.nombre = @"Mock";
    [actual setValue:fuente forKey:@"fuente"];
    [actual capturar];
    assert([esperar(@"pantalla")[@"si"] boolValue] && tomadas == 1);
    // La guía funciona con control apagado. Nunca usa el cuadro anterior.
    assert(![[actual valueForKey:@"control"] boolValue]);
    assert((ordenar(@{@"tipo":@"foto", @"pedido":@"ff-nueva", @"ms":@0})));
    NSDictionary *foto = esperar(@"foto");
    assert(tomadas == 2 && [foto[@"pedido"] isEqual:@"ff-nueva"] && [foto[@"ventana"] intValue] == 42);
    assert([foto[@"ancho"] intValue] == 64 && [foto[@"alto"] intValue] == 48 && foto[@"barra"]);
    struct stat info;
    assert(stat([foto[@"ruta"] fileSystemRepresentation], &info) == 0 && (info.st_mode & 0777) == 0600);
    assert([[foto[@"ruta"] stringByDeletingLastPathComponent] isEqual:[carpeta stringByAppendingPathComponent:@"abc"]]);
    fuente.ventana = 7;
    assert((ordenar(@{@"tipo":@"foto", @"pedido":@"ff-privada"})));
    NSDictionary *sinFoto = esperar(@"foto");
    assert(!sinFoto[@"ruta"] && [sinFoto[@"ventana"] intValue] == 0 && [sinFoto[@"pedido"] isEqual:@"ff-privada"]);
    esperar(@"error");
    fuente.ventana = 42;
    [actual controlar:nil];
    assert([esperar(@"control")[@"si"] boolValue]);
    assert((ordenar(@{@"tipo":@"estado", @"control":@YES})));
    assert((ordenar(@{@"tipo":@"confirmar", @"texto":@"Approve?", @"pedido":@"ff-a"})));
    assert((ordenar(@{@"tipo":@"confirmar", @"texto":@"", @"pedido":@""})));
    [actual confirmar:[actual valueForKey:@"aprobar"]];
    assert(!siguiente());
    assert((ordenar(@{@"tipo":@"confirmar", @"texto":@"Approve?", @"pedido":@"ff-b"})));
    [actual confirmar:[actual valueForKey:@"aprobar"]];
    NSDictionary *confirmado = esperar(@"confirmado");
    assert([confirmado[@"pedido"] isEqual:@"ff-b"] && [confirmado[@"si"] boolValue]);
    assert((ordenar(@{@"tipo":@"confirmar", @"texto":@"Approve?", @"pedido":@"ff-c"})));
    [actual confirmar:[actual valueForKey:@"rechazar"]];
    NSDictionary *cancelado = esperar(@"confirmado");
    assert([cancelado[@"pedido"] isEqual:@"ff-c"] && ![cancelado[@"si"] boolValue]);
    [actual parar:nil]; esperar(@"parar");
    [actual capturar];
    NSDate *limite = [NSDate dateWithTimeIntervalSinceNow:2];
    while ([[actual valueForKey:@"ocupada"] boolValue] && limite.timeIntervalSinceNow > 0)
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
    T4Instante *ultima = [(NSArray *)[actual valueForKeyPath:@"historial.fotos"] lastObject];
    inyectarAudio([actual valueForKey:@"micro"]);
    esperar(@"listoMicro");
    assert(!siguiente());
    assert(ordenar(@{@"tipo":@"terminar"}));
    NSDictionary *finPantalla = esperar(@"pantalla");
    assert(![finPantalla[@"si"] boolValue] && [finPantalla[@"alTerminar"] boolValue]);
    NSDictionary *audio = esperar(@"audio");
    NSData *pcm = [NSData dataWithContentsOfFile:audio[@"ruta"]];
    assert(pcm.length == 2468 && ((const int16_t *)pcm.bytes)[0] == -700 && ((const int16_t *)pcm.bytes)[1233] == 700);
    assert([audio[@"desde"] longLongValue] <= [audio[@"ms"] longLongValue]);
    esperar(@"fin");
    assert(ordenar(@{@"tipo":@"terminar"}) && !siguiente());
    assert((ordenar(@{@"tipo":@"foto", @"pedido":@"tardia", @"ms":@(ultima.ms)})));
    assert(esperar(@"foto")[@"ruta"]);
    assert((ordenar(@{@"tipo":@"foto", @"pedido":@"otra", @"ms":@(ultima.ms)})));
    assert(!esperar(@"foto")[@"ruta"] && tomadas == 4);
    assert(ordenar(@{@"tipo":@"cerrar"}));
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"b", @"dictado":@YES, @"sinMicro":@YES, @"carpeta":carpeta})));
    assert(![actual valueForKey:@"compartir"]);
    [actual compartir:nil];
    assert(!siguiente() && tomadas == 4);
    [actual cancelar:nil];
    assert([esperar(@"cancelar")[@"sesion"] isEqual:@"b"]);
    assert(ordenar(@{@"tipo":@"cerrar"}));
    assert(!siguiente());
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"anterior", @"sinMicro":@YES, @"carpeta":carpeta})));
    [actual setValue:fuente forKey:@"fuente"];
    [actual capturar];
    assert(ordenar(@{@"tipo":@"cerrar"}));
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"nueva", @"sinMicro":@YES, @"carpeta":carpeta})));
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.035]];
    assert(!siguiente());
    for (int i = 0; i < 140; i++) [actual parar:nil];
    assert(novedades.count == 128);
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
    NSString *dir = [carpeta stringByAppendingPathComponent:@"clips"];
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"clips", @"sinMicro":@YES, @"carpeta":dir})));
    NSButton *boton = [actual valueForKey:@"grabar"];
    assert(boton.enabled && [boton.toolTip isEqual:@"Record screen"]);
    T4Fuente *fuente = [T4Fuente new];
    fuente.ventana = 42;
    fuente.nombre = @"Synthetic";
    [actual setValue:fuente forKey:@"fuente"];
    [actual setValue:@YES forKey:@"grabarAlCompartir"];
    [actual empezarFotos];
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

    dir = [carpeta stringByAppendingPathComponent:@"cancelar"];
    assert((ordenar(@{@"tipo":@"abrir", @"sesion":@"cancelar", @"sinMicro":@YES, @"carpeta":dir})));
    [actual setValue:[T4Fuente new] forKey:@"fuente"];
    [actual empezarFotos];
    esperar(@"pantalla");
    [actual grabar:nil];
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.3]];
    [actual cancelar:nil];
    esperar(@"cancelar");
    dispatch_sync([actual valueForKey:@"imagenes"], ^{});
    assert(!siguiente() && ![NSFileManager.defaultManager contentsOfDirectoryAtPath:dir error:NULL].count);
    assert(ordenar(@{@"tipo":@"cerrar"}));
}

int main(void) {
    @autoreleasepool {
        char directorio[] = "/tmp/t4-voz-test.XXXXXX";
        assert(mkdtemp(directorio));
        carpeta = [NSString stringWithUTF8String:directorio];
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        prepararDobles();
        probarFrases();
        probarMonitores();
        probarFotos();
        probarAcople();
        probarContrato();
        probarVideo();
        assert([NSFileManager.defaultManager removeItemAtPath:carpeta error:NULL]);
        puts("OK: audio, fotos, privacidad, barra, contrato, cierre y reapertura");
    }
    return 0;
}
