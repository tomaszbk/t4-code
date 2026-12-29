// Sesión nativa de voz y anotación. Blood conserva el destino, el borrador y el control.
// El panel y el historial viven en main. El micrófono y las imágenes tienen colas propias.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import "pantallas.h"
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#import <ImageIO/ImageIO.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

static int64_t reloj(void) {
    return CMTimeConvertScale(CMClockGetTime(CMClockGetHostTimeClock()), 16000, kCMTimeRoundingMethod_Default).value;
}

static NSString *cadena(id s) { return [s isKindOfClass:NSString.class] ? s : @""; }

// El directorio abierto queda fijado durante la sesión. Ningún nombre de archivo viene del JSON.
@interface T4Carpeta : NSObject
@property (nonatomic, readonly) NSString *ruta;
- (instancetype)initConRuta:(NSString *)ruta;
- (NSString *)guardar:(NSData *)datos extension:(NSString *)ext;
@end

@implementation T4Carpeta {
    int _fd;
    NSString *_ruta;
}
- (instancetype)initConRuta:(NSString *)ruta {
    if ((self = [super init])) {
        _fd = -1;
        if (!ruta.isAbsolutePath || [ruta containsString:@"\0"]) return nil;
        _fd = open(ruta.fileSystemRepresentation, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW);
        if (_fd < 0) return nil;
        struct stat info;
        if (fstat(_fd, &info) != 0 || info.st_uid != geteuid() || (info.st_mode & 0077)) return nil;
        _ruta = [ruta copy];
    }
    return self;
}
- (void)dealloc { if (_fd >= 0) close(_fd); }
- (NSString *)guardar:(NSData *)datos extension:(NSString *)ext {
    if (!datos.length) return nil;
    NSString *archivo = [NSUUID.UUID.UUIDString stringByAppendingPathExtension:ext];
    int fd = openat(_fd, archivo.UTF8String, O_CREAT | O_EXCL | O_WRONLY | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd < 0) return nil;
    const uint8_t *p = datos.bytes;
    size_t faltan = datos.length;
    while (faltan) {
        ssize_t n = write(fd, p, faltan);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        faltan -= n;
        p += n;
    }
    if (close(fd) != 0 || faltan) {
        unlinkat(_fd, archivo.UTF8String, 0);
        return nil;
    }
    return [_ruta stringByAppendingPathComponent:archivo];
}
@end

// En la cola de imágenes se escribe directamente desde el cuadro ya verificado.
// Los tiempos son los del reloj de captura aunque el codificador salte cuadros.
@interface T4Video : NSObject
@property (nonatomic, copy) NSString *ruta;
@property (nonatomic) int64_t inicio;
- (BOOL)agregar:(CGImageRef)imagen ms:(int64_t)ms;
- (void)terminar:(int64_t)ms completo:(void (^)(BOOL))completo;
- (void)cancelar;
@end

@implementation T4Video {
    AVAssetWriter *_archivo;
    AVAssetWriterInput *_entrada;
    AVAssetWriterInputPixelBufferAdaptor *_pixeles;
    int64_t _ultimo;
    BOOL _fallo, _escrito;
}
- (BOOL)abrir:(CGImageRef)imagen {
    CGFloat x = CGImageGetWidth(imagen), y = CGImageGetHeight(imagen);
    CGFloat escala = MIN(1., 1280. / MAX(x, y));
    NSInteger w = MAX(2, 2 * lround(x * escala / 2)), h = MAX(2, 2 * lround(y * escala / 2));
    NSURL *url = [NSURL fileURLWithPath:_ruta];
    _archivo = [AVAssetWriter assetWriterWithURL:url fileType:AVFileTypeMPEG4 error:NULL];
    if (!_archivo) return NO;
    NSDictionary *ajustes = @{ AVVideoCodecKey:AVVideoCodecTypeH264, AVVideoWidthKey:@(w), AVVideoHeightKey:@(h),
        AVVideoCompressionPropertiesKey:@{AVVideoAverageBitRateKey:@420000, AVVideoExpectedSourceFrameRateKey:@10,
                                         AVVideoMaxKeyFrameIntervalKey:@40, AVVideoAllowFrameReorderingKey:@NO} };
    _entrada = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:ajustes];
    _entrada.expectsMediaDataInRealTime = YES;
    NSDictionary *atributos = @{ (id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA),
        (id)kCVPixelBufferWidthKey:@(w), (id)kCVPixelBufferHeightKey:@(h), (id)kCVPixelBufferCGBitmapContextCompatibilityKey:@YES };
    _pixeles = [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:_entrada
                                                                            sourcePixelBufferAttributes:atributos];
    if (![_archivo canAddInput:_entrada]) return NO;
    [_archivo addInput:_entrada];
    if (![_archivo startWriting]) return NO;
    [_archivo startSessionAtSourceTime:kCMTimeZero];
    return _pixeles.pixelBufferPool != NULL;
}

- (BOOL)escribir:(CGImageRef)imagen ms:(int64_t)ms {
    if (!_archivo && ![self abrir:imagen]) return NO;
    if (_archivo.status != AVAssetWriterStatusWriting) return NO;
    if (_escrito && (ms <= _ultimo || !_entrada.readyForMoreMediaData)) return YES;
    CVPixelBufferRef buffer = NULL;
    if (CVPixelBufferPoolCreatePixelBuffer(NULL, _pixeles.pixelBufferPool, &buffer) != kCVReturnSuccess) return NO;
    BOOL ok = NO;
    if (CVPixelBufferLockBaseAddress(buffer, 0) == kCVReturnSuccess) {
        size_t w = CVPixelBufferGetWidth(buffer), h = CVPixelBufferGetHeight(buffer);
        CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef c = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(buffer), w, h, 8,
            CVPixelBufferGetBytesPerRow(buffer), rgb, kCGBitmapByteOrder32Little | (CGBitmapInfo)kCGImageAlphaNoneSkipFirst);
        CGColorSpaceRelease(rgb);
        if (c) {
            CGFloat x = CGImageGetWidth(imagen), y = CGImageGetHeight(imagen);
            CGFloat escala = MIN(w / x, h / y);
            CGContextSetRGBFillColor(c, 0, 0, 0, 1);
            CGContextFillRect(c, CGRectMake(0,0,w,h));
            CGContextDrawImage(c, CGRectMake((w-x*escala)/2, (h-y*escala)/2, x*escala, y*escala), imagen);
            CGContextRelease(c);
            ok = YES;
        }
        CVPixelBufferUnlockBaseAddress(buffer, 0);
    }
    if (ok) ok = [_pixeles appendPixelBuffer:buffer withPresentationTime:CMTimeMake(ms, 1000)];
    CVPixelBufferRelease(buffer);
    if (ok) { _escrito = YES; _ultimo = ms; }
    return ok;
}
- (BOOL)agregar:(CGImageRef)imagen ms:(int64_t)ms {
    if (_fallo || ![self escribir:imagen ms:ms]) { _fallo = YES; return NO; }
    struct stat st;
    return stat(_ruta.fileSystemRepresentation, &st) || st.st_size < 45000000;
}
- (void)cancelar {
    if (_archivo.status == AVAssetWriterStatusWriting) [_archivo cancelWriting];
    unlink(_ruta.fileSystemRepresentation);
}
- (void)terminar:(int64_t)ms completo:(void (^)(BOOL))completo {
    if (_fallo || !_escrito || _archivo.status != AVAssetWriterStatusWriting) {
        [self cancelar];
        completo(NO);
        return;
    }
    [_archivo endSessionAtSourceTime:CMTimeMake(MAX(ms, _ultimo + 1), 1000)];
    [_entrada markAsFinished];
    [_archivo finishWritingWithCompletionHandler:^{
        struct stat st;
        const char *ruta = self->_ruta.fileSystemRepresentation;
        BOOL ok = self->_archivo.status == AVAssetWriterStatusCompleted && !chmod(ruta, 0600) &&
            !stat(ruta, &st) && st.st_size > 0 && st.st_size <= 50000000;
        if (!ok) unlink(ruta);
        completo(ok);
    }];
}
@end

#include "../src/voz_pcm.h"

@interface T4Frases : NSObject
@property (copy) void (^frase)(NSData *, int64_t);
@property (nonatomic) double nivel;
- (void)recibir:(const int16_t *)pcm cantidad:(NSUInteger)n desde:(int64_t)muestra;
- (void)vaciar;
@end

static void entregarPCM(void *contexto, const int16_t *pcm, size_t n, int64_t desde) {
    T4Frases *receptor = (__bridge T4Frases *)contexto;
    receptor.frase([NSData dataWithBytes:pcm length:n * sizeof(int16_t)], desde);
}

@implementation T4Frases {
    T4FrasePCM _audio;
}
- (void)recibir:(const int16_t *)pcm cantidad:(NSUInteger)n desde:(int64_t)muestra {
    t4_pcm_recibir(&_audio, pcm, n, muestra, (__bridge void *)self, entregarPCM);
    self.nivel = _audio.nivel;
}
- (void)vaciar {
    t4_pcm_vaciar(&_audio, (__bridge void *)self, entregarPCM);
}
@end

@interface T4Micro : NSObject <AVCaptureAudioDataOutputSampleBufferDelegate>
@property (copy) void (^evento)(NSDictionary *);
@property (nonatomic) int64_t inicio;
@property (atomic) double nivel;
@property (atomic) int64_t ultima;
@property (nonatomic, strong) T4Carpeta *carpeta;
- (void)iniciar;
- (void)detener:(BOOL)guardar alTerminar:(dispatch_block_t)fin;
@end

@implementation T4Micro {
    dispatch_queue_t _cola;
    AVCaptureSession *_captura;
    AVAudioConverter *_conversor;
    AVCaptureAudioDataOutput *_salida;
    T4Frases *_frases;
    BOOL _listo;
}
- (instancetype)init {
    if ((self = [super init])) _cola = dispatch_queue_create("t4.voz.micro", DISPATCH_QUEUE_SERIAL);
    return self;
}
- (void)avisar:(NSDictionary *)evento {
    dispatch_async(dispatch_get_main_queue(), ^{ self.evento(evento); });
}
- (void)apagar:(BOOL)guardar {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [_salida setSampleBufferDelegate:nil queue:NULL];
    _salida = nil;
    [_captura stopRunning];
    _captura = nil;
    _conversor = nil;
    if (guardar) [_frases vaciar];
    _frases = nil;
    self.nivel = 0;
    _listo = NO;
}
- (void)detener:(BOOL)guardar alTerminar:(dispatch_block_t)fin {
    dispatch_async(_cola, ^{
        [self apagar:guardar];
        if (!guardar) self.carpeta = nil;
        if (fin) dispatch_async(dispatch_get_main_queue(), fin);
    });
}
- (void)fallo {
    [self apagar:YES];
    [self avisar:@{@"tipo":@"error", @"texto":@"Microphone unavailable. Check your input device or type a note."}];
}
- (void)interrumpida:(NSNotification *)aviso {
    dispatch_async(_cola, ^{
        if (aviso.object == self->_captura) [self fallo];
    });
}
- (void)prepararFrases {
    _frases = [T4Frases new];
    __weak T4Micro *debil = self;
    _frases.frase = ^(NSData *pcm, int64_t desde) {
        T4Micro *micro = debil;
        NSString *ruta = [micro.carpeta guardar:pcm extension:@"pcm"];
        [micro avisar:ruta ? @{@"tipo":@"audio", @"ruta":ruta, @"desde":@(desde)}
            : @{@"tipo":@"error", @"texto":@"Could not save the recording."}];
    };
}
- (void)iniciar {
    dispatch_async(_cola, ^{
        if (self->_captura) return;
        AVCaptureDevice *dispositivo = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeAudio];
        NSError *error = nil;
        AVCaptureDeviceInput *entrada = dispositivo ? [AVCaptureDeviceInput deviceInputWithDevice:dispositivo error:&error] : nil;
        if (!entrada) {
            [self avisar:@{@"tipo":@"error", @"texto":error.localizedDescription ?: @"No input device. Choose a microphone in Sound settings."}];
            return;
        }
        AVCaptureSession *captura = [AVCaptureSession new];
        AVCaptureAudioDataOutput *salida = [AVCaptureAudioDataOutput new];
        // Capturar en el formato del dispositivo. Algunos controladores no admiten
        // imponer 16 kHz desde AVCaptureAudioDataOutput.
        if (![captura canAddInput:entrada]) { [self fallo]; return; }
        [captura addInput:entrada];
        if (![captura canAddOutput:salida]) { [self fallo]; return; }
        [captura addOutput:salida];
        self->_captura = captura;
        self->_salida = salida;
        [self prepararFrases];
        [salida setSampleBufferDelegate:self queue:self->_cola];
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(interrumpida:)
                                                  name:AVCaptureSessionRuntimeErrorNotification object:captura];
        [captura startRunning];
        if (!captura.isRunning) { [self fallo]; return; }
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC), self->_cola, ^{
            if (self->_salida == salida && !self->_listo) [self fallo];
        });
    });
}
// Un conversor por formato para mantener la fase y el filtro entre bloques.
- (NSData *)pcm16:(CMSampleBufferRef)buffer formato:(CMAudioFormatDescriptionRef)formato {
    const AudioStreamBasicDescription *a = CMAudioFormatDescriptionGetStreamBasicDescription(formato);
    CMItemCount muestras = CMSampleBufferGetNumSamples(buffer);
    if (!a || a->mFormatID != kAudioFormatLinearPCM || !isfinite(a->mSampleRate) ||
        a->mSampleRate < 8000 || a->mSampleRate > 384000 || !a->mChannelsPerFrame ||
        a->mChannelsPerFrame > 32 || muestras <= 0 || muestras > a->mSampleRate) return nil;
    AVAudioFormat *entrada = [[AVAudioFormat alloc] initWithStreamDescription:a];
    if (!entrada) return nil;
    AVAudioPCMBuffer *datos = [[AVAudioPCMBuffer alloc] initWithPCMFormat:entrada frameCapacity:(AVAudioFrameCount)muestras];
    if (!datos) return nil;
    datos.frameLength = (AVAudioFrameCount)muestras;
    if (CMSampleBufferCopyPCMDataIntoAudioBufferList(buffer, 0, (int32_t)muestras, datos.mutableAudioBufferList) != noErr) return nil;
    if (entrada.commonFormat == AVAudioPCMFormatInt16 && entrada.channelCount == 1 && entrada.sampleRate == 16000)
        return [NSData dataWithBytes:datos.int16ChannelData[0] length:datos.frameLength * sizeof(int16_t)];
    if (![_conversor.inputFormat isEqual:entrada]) {
        AVAudioFormat *destino = [[AVAudioFormat alloc] initWithCommonFormat:AVAudioPCMFormatInt16 sampleRate:16000 channels:1 interleaved:YES];
        _conversor = [[AVAudioConverter alloc] initFromFormat:entrada toFormat:destino];
        if (!_conversor) return nil;
    }
    AVAudioFrameCount capacidad = (AVAudioFrameCount)ceil(muestras * 16000.0 / entrada.sampleRate) + 128;
    AVAudioPCMBuffer *salida = [[AVAudioPCMBuffer alloc] initWithPCMFormat:_conversor.outputFormat frameCapacity:capacidad];
    if (!salida) return nil;
    __block BOOL entregado = NO;
    AVAudioConverterOutputStatus estado = [_conversor convertToBuffer:salida error:NULL
        withInputFromBlock:^AVAudioBuffer *(AVAudioPacketCount cantidad, AVAudioConverterInputStatus *status) {
            (void)cantidad;
            if (entregado) { *status = AVAudioConverterInputStatus_NoDataNow; return nil; }
            entregado = YES;
            *status = AVAudioConverterInputStatus_HaveData;
            return datos;
        }];
    if (estado == AVAudioConverterOutputStatus_Error) return nil;
    return [NSData dataWithBytes:salida.int16ChannelData[0] length:salida.frameLength * sizeof(int16_t)];
}

- (void)captureOutput:(AVCaptureOutput *)salida didOutputSampleBuffer:(CMSampleBufferRef)buffer
       fromConnection:(AVCaptureConnection *)conexion {
    (void)conexion;
    if (salida != _salida || !CMSampleBufferDataIsReady(buffer)) return;
    CMAudioFormatDescriptionRef formato = CMSampleBufferGetFormatDescription(buffer);
    NSData *pcm = formato ? [self pcm16:buffer formato:formato] : nil;
    if (!pcm) { [self fallo]; return; }
    size_t n = pcm.length;
    if (!n) return;
    self.ultima = reloj();
    if (!_listo) {
        _listo = YES;
        [self avisar:@{@"tipo":@"listoMicro"}];
    }
    int64_t ahora = reloj(), inicio = ahora - (int64_t)n / 2;
    CMTime pts = CMSampleBufferGetPresentationTimeStamp(buffer);
    CMClockRef origen = _captura.synchronizationClock;
    if (origen && CMTIME_IS_NUMERIC(pts)) {
        CMTime t = CMSyncConvertTime(pts, origen, CMClockGetHostTimeClock());
        if (CMTIME_IS_NUMERIC(t)) {
            int64_t s = CMTimeConvertScale(t, 16000, kCMTimeRoundingMethod_Default).value;
            if (s <= ahora && s >= ahora - 32000) inicio = s;
        }
    }
    [_frases recibir:pcm.bytes cantidad:n / 2 desde:MAX(0, inicio - _inicio)];
    self.nivel = _frases.nivel;
}
@end

// Los gestores de contraseñas no se ofrecen para compartir. Para una foto pedida por Freefall se
// descarta el cuadro si el foco es secreto o indeterminado. No se lee el valor de ningún control.
static BOOL esGestor(NSString *nombre, NSString *identificador) {
    NSString *s = [[[nombre.lowercaseString componentsSeparatedByCharactersInSet:
        NSCharacterSet.alphanumericCharacterSet.invertedSet] componentsJoinedByString:@""]
        stringByAppendingFormat:@" %@", identificador.lowercaseString];
    for (NSString *clave in @[@"1password", @"onepassword", @"keepass", @"bitwarden", @"dashlane",
                               @"lastpass", @"protonpass", @"proton.pass", @"protonmail.pass",
                               @"keychainaccess", @"passwords", @"securityagent"]) {
        if ([s containsString:clave]) return YES;
    }
    return NO;
}

static id atributo(id objeto, CFStringRef nombre, BOOL *fallo) {
    if (!objeto || CFGetTypeID((__bridge CFTypeRef)objeto) != AXUIElementGetTypeID()) {
        *fallo = YES;
        return nil;
    }
    CFTypeRef valor = NULL;
    if (!CFEqual(nombre, kAXFocusedApplicationAttribute))
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)objeto, 0.08f);
    AXError e = AXUIElementCopyAttributeValue((__bridge AXUIElementRef)objeto, nombre, &valor);
    if (e != kAXErrorSuccess && e != kAXErrorNoValue && e != kAXErrorAttributeUnsupported) *fallo = YES;
    return CFBridgingRelease(valor);
}

static BOOL protegido(NSString *rol, NSString *subrol) {
    for (NSString *s in @[rol, subrol]) {
        if ([s localizedCaseInsensitiveContainsString:@"secure"] ||
            [s localizedCaseInsensitiveContainsString:@"password"]) return YES;
    }
    return NO;
}

// Un árbol que no se puede recorrer entero no se da por seguro.
static BOOL arbolSeguro(id raiz) {
    if (!raiz) return NO;
    NSMutableArray *pendientes = [NSMutableArray arrayWithObject:raiz];
    int64_t limite = reloj() + 4800;
    for (int i = 0; pendientes.count; i++) {
        if (i >= 600 || reloj() > limite) return NO;
        id nodo = pendientes.lastObject;
        [pendientes removeLastObject];
        BOOL fallo = NO;
        NSString *rol = cadena(atributo(nodo, kAXRoleAttribute, &fallo));
        NSString *sub = cadena(atributo(nodo, kAXSubroleAttribute, &fallo));
        if (protegido(rol, sub)) return NO;
        id hijos = atributo(nodo, kAXChildrenAttribute, &fallo);
        if (fallo || !rol.length) return NO;
        if ([hijos isKindOfClass:NSArray.class]) {
            if ([hijos count] + pendientes.count > 600) return NO;
            [pendientes addObjectsFromArray:hijos];
        }
        if (i == 0 && !pendientes.count) return NO;
    }
    return YES;
}

static NSString *const sinAX = @"Allow T4 in Privacy & Security → Accessibility to ask for help with this window.";
static NSString *const privado = @"Sharing paused. Move away from private fields or select a different window.";

static BOOL mismoMarco(id ventana, CGRect marco) {
    BOOL fallo = NO;
    id lugar = atributo(ventana, kAXPositionAttribute, &fallo);
    id medida = atributo(ventana, kAXSizeAttribute, &fallo);
    CGRect ax = CGRectZero;
    return !fallo && lugar && medida &&
        CFGetTypeID((__bridge CFTypeRef)lugar) == AXValueGetTypeID() &&
        CFGetTypeID((__bridge CFTypeRef)medida) == AXValueGetTypeID() &&
        AXValueGetValue((__bridge AXValueRef)lugar, kAXValueCGPointType, &ax.origin) &&
        AXValueGetValue((__bridge AXValueRef)medida, kAXValueCGSizeType, &ax.size) &&
        CGRectEqualToRect(ax, marco);
}

// Solo para la foto que se le manda a un modelo. Las de las notas quedan en el borrador, como en Rune.
static NSString *revisarFoco(pid_t pid, CGRect marco, BOOL explorar) {
    if (!AXIsProcessTrusted()) return sinAX;
    if (IsSecureEventInputEnabled()) return privado;
    BOOL fallo = NO;
    id app = CFBridgingRelease(AXUIElementCreateApplication(pid));
    id foco = atributo(app, kAXFocusedUIElementAttribute, &fallo);
    if (fallo) return privado;
    if (foco) {
        NSString *rol = cadena(atributo(foco, kAXRoleAttribute, &fallo));
        NSString *sub = cadena(atributo(foco, kAXSubroleAttribute, &fallo));
        if (fallo || !rol.length || protegido(rol, sub)) return privado;
        if ([rol isEqual:@"AXWebArea"] && !arbolSeguro(foco)) return privado;
    }
    id ventana = atributo(app, kAXFocusedWindowAttribute, &fallo);
    if (!mismoMarco(ventana, marco)) {
        // El foco de la aplicación puede pertenecer a otra de sus ventanas.
        ventana = nil;
        id ventanas = atributo(app, kAXWindowsAttribute, &fallo);
        if ([ventanas isKindOfClass:NSArray.class] && [ventanas count] <= 64) {
            for (id v in ventanas) if (mismoMarco(v, marco)) { ventana = v; break; }
        }
    }
    if (fallo || !ventana || (explorar && !arbolSeguro(ventana))) return privado;
    return nil;
}

// La captura de ventana usa siempre el filtro independiente de ScreenCaptureKit.
// El rectángulo de Quartz sirve para ubicar el lápiz y verificar la identidad y el tamaño.
@interface T4Fuente : NSObject
@property (nonatomic, strong) SCContentFilter *filtro;
@property (nonatomic) CGWindowID ventana;
@property (nonatomic) pid_t pid;
@property (nonatomic) CGDirectDisplayID pantalla;
@property (nonatomic) CGRect monitor, zona;
@property (nonatomic, copy) NSString *nombre;
@property (atomic) BOOL cancelada;
- (CGRect)marco;
@end

@implementation T4Fuente
- (CGRect)marco {
    if (self.cancelada) return CGRectNull;
    if (!_ventana) {
        if (!_pantalla || !CGDisplayIsActive(_pantalla) || !CGRectEqualToRect(_monitor, CGDisplayBounds(_pantalla)) ||
            CGRectIsEmpty(_zona) || !CGRectContainsRect(_monitor, _zona)) return CGRectNull;
    }
    CGWindowListOption opciones = _ventana ? kCGWindowListOptionIncludingWindow :
        (kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements);
    NSArray *lista = CFBridgingRelease(CGWindowListCopyWindowInfo(opciones, _ventana));
    if (!lista) return CGRectNull;
    for (NSDictionary *d in lista) {
        pid_t pid = [d[(id)kCGWindowOwnerPID] intValue];
        CGRect r = CGRectZero;
        NSDictionary *limites = d[(id)kCGWindowBounds];
        if (!limites || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)limites, &r)) continue;
        if (_ventana) {
            if ([d[(id)kCGWindowNumber] unsignedIntValue] != _ventana || pid != _pid ||
                ![d[(id)kCGWindowIsOnscreen] boolValue] || [d[(id)kCGWindowLayer] intValue] != 0) return CGRectNull;
        } else if (!CGRectIntersectsRect(_zona, r)) continue;
        NSString *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:pid].bundleIdentifier;
        if (esGestor(cadena(d[(id)kCGWindowOwnerName]), bundle) ||
            ([bundle isEqual:@"com.apple.systempreferences"] && [d[(id)kCGWindowName] isEqual:@"Passwords"])) return CGRectNull;
        if (_ventana) return r;
    }
    return _ventana ? CGRectNull : _zona;
}
@end

static SCStreamConfiguration *ajustes(T4Fuente *fuente, CGRect marco) {
    if (CGRectIsEmpty(marco) || !isfinite(marco.size.width) || !isfinite(marco.size.height)) return nil;
    if (!fuente.ventana && (!CGRectContainsRect(fuente.monitor, marco) || !CGRectEqualToRect(fuente.zona, marco))) return nil;
    SCStreamConfiguration *c = [SCStreamConfiguration new];
    if (!fuente.ventana) c.sourceRect = CGRectOffset(marco, -fuente.monitor.origin.x, -fuente.monitor.origin.y);
    c.showsCursor = NO;
    c.includeChildWindows = NO;
    c.ignoreShadowsSingleWindow = YES;
    c.ignoreGlobalClipSingleWindow = YES;
    c.scalesToFit = YES;
    c.shouldBeOpaque = YES;
    CGFloat escala = MIN(2.0, 1600.0 / MAX(marco.size.width, marco.size.height));
    c.width = MAX(2, 2 * lround(marco.size.width * escala / 2));
    c.height = MAX(2, 2 * lround(marco.size.height * escala / 2));
    return c;
}

// Los trazos se pintan tanto en el panel transparente como en el PNG, en puntos con
// origen superior izquierdo. La barra, el marco y el panel nunca entran en la captura.
typedef NS_ENUM(NSInteger, T4Herramienta) { T4Puntero, T4Lapiz, T4Flecha, T4Caja, T4Recorte };

@interface T4Trazo : NSObject
@property (nonatomic) T4Herramienta tipo;
@property (nonatomic, strong) NSMutableArray<NSValue *> *puntos;
- (void)pintar:(CGContextRef)c;
@end

static CGRect entre(CGPoint a, CGPoint b) {
    return CGRectMake(MIN(a.x,b.x), MIN(a.y,b.y), fabs(b.x-a.x), fabs(b.y-a.y));
}

@implementation T4Trazo
- (void)pintar:(CGContextRef)c {
    CGPoint a = _puntos.firstObject.pointValue, b = _puntos.lastObject.pointValue;
    CGContextSetLineWidth(c, 3.5);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    CGContextSetRGBStrokeColor(c, 1, 0.21, 0.25, 1);
    if (_tipo == T4Caja || _tipo == T4Recorte) {
        if (_tipo == T4Recorte) {
            CGContextClearRect(c, entre(a,b));
            CGContextSetRGBStrokeColor(c, 0.25, 0.85, 1, 1);
            CGContextSetLineWidth(c, 2);
        }
        CGContextStrokeRect(c, entre(a,b));
        return;
    }
    CGContextMoveToPoint(c, a.x, a.y);
    for (NSValue *p in _puntos) CGContextAddLineToPoint(c, p.pointValue.x, p.pointValue.y);
    if (_tipo == T4Flecha) {
        CGFloat angulo = atan2(b.y - a.y, b.x - a.x);
        CGFloat largo = MIN(18, 0.45 * hypot(b.y - a.y, b.x - a.x));
        for (int lado = -1; lado <= 1; lado += 2) {
            CGContextMoveToPoint(c, b.x, b.y);
            CGContextAddLineToPoint(c, b.x - largo * cos(angulo + lado * 0.55), b.y - largo * sin(angulo + lado * 0.55));
        }
    }
    CGContextStrokePath(c);
}
@end

static NSData *codificar(CGImageRef imagen, BOOL png) {
    if (!imagen) return nil;
    NSMutableData *datos = [NSMutableData data];
    CGImageDestinationRef salida = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)datos,
        png ? CFSTR("public.png") : CFSTR("public.jpeg"), 1, NULL);
    if (!salida) return nil;
    NSDictionary *opciones = png ? nil : @{(id)kCGImageDestinationLossyCompressionQuality:@0.9};
    CGImageDestinationAddImage(salida, imagen, (__bridge CFDictionaryRef)opciones);
    BOOL ok = CGImageDestinationFinalize(salida);
    CFRelease(salida);
    return ok ? datos : nil;
}

@interface T4Instante : NSObject
@property (nonatomic) int64_t ms, hasta;
@property (nonatomic) CGPoint puntero;
@property (nonatomic) CGRect marco;
@property (nonatomic) CGWindowID ventana;
@property (nonatomic, strong) NSData *jpeg;
@property (nonatomic, strong) id cuadro; // CGImage transitoria, nunca se guarda en el historial
@property (nonatomic, copy) NSArray<T4Trazo *> *tinta;
@property (nonatomic) BOOL usada, guia;
@property (nonatomic, strong) NSData *png;
- (NSData *)pngConTrazos:(NSArray<T4Trazo *> *)trazos marcar:(BOOL)marcar;
@end

@implementation T4Instante
- (NSData *)pngConTrazos:(NSArray<T4Trazo *> *)trazos marcar:(BOOL)marcar {
    if (_png) return _png;
    if (!_jpeg || CGRectIsEmpty(_marco)) return nil;
    CGImageSourceRef fuente = CGImageSourceCreateWithData((__bridge CFDataRef)_jpeg, NULL);
    if (!fuente) return nil;
    CGImageRef imagen = CGImageSourceCreateImageAtIndex(fuente, 0, NULL);
    CFRelease(fuente);
    if (!imagen) return nil;
    size_t w = CGImageGetWidth(imagen), h = CGImageGetHeight(imagen);
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(NULL, w, h, 8, 0, rgb, (CGBitmapInfo)kCGImageAlphaNoneSkipLast);
    CGColorSpaceRelease(rgb);
    if (!c) { CGImageRelease(imagen); return nil; }
    CGContextDrawImage(c, CGRectMake(0,0,w,h), imagen);
    CGImageRelease(imagen);
    CGContextTranslateCTM(c, 0, h);
    CGContextScaleCTM(c, w / _marco.size.width, -(CGFloat)h / _marco.size.height);
    if (marcar && CGRectContainsPoint(_marco, _puntero)) {
        CGRect aro = CGRectMake(_puntero.x - _marco.origin.x - 11, _puntero.y - _marco.origin.y - 11, 22, 22);
        CGContextSetRGBStrokeColor(c, 1, 1, 1, 0.9);
        CGContextSetLineWidth(c, 5);
        CGContextStrokeEllipseInRect(c, aro);
        CGContextSetRGBStrokeColor(c, 0.98, 0.16, 0.2, 1);
        CGContextSetLineWidth(c, 3);
        CGContextStrokeEllipseInRect(c, aro);
    }
    for (T4Trazo *trazo in trazos) [trazo pintar:c];
    CGImageRef final = CGBitmapContextCreateImage(c);
    CGContextRelease(c);
    NSData *png = codificar(final, YES);
    if (final) CGImageRelease(final);
    return png;
}
@end

// La memoria y el tiempo son límites independientes. Un pedido tardío jamás provoca
// una foto actual ni cruza el comienzo de una selección o el hueco de una pausa.
@interface T4Historial : NSObject
@property (nonatomic, readonly) NSMutableArray<T4Instante *> *fotos;
- (void)agregar:(T4Instante *)foto;
- (T4Instante *)en:(int64_t)ms;
@end
@implementation T4Historial {
    NSUInteger _bytes;
}
- (instancetype)init {
    if ((self = [super init])) _fotos = [NSMutableArray array];
    return self;
}
- (void)agregar:(T4Instante *)foto {
    foto.hasta = foto.ms + 800;
    _bytes += foto.jpeg.length;
    [_fotos addObject:foto];
    while (_fotos.count > 96 || _bytes > 32 * 1024 * 1024 || foto.ms - _fotos.firstObject.ms > 30000) {
        _bytes -= _fotos.firstObject.jpeg.length;
        [_fotos removeObjectAtIndex:0];
        if (!_fotos.count) break;
    }
}
- (T4Instante *)en:(int64_t)ms {
    for (T4Instante *foto in _fotos.reverseObjectEnumerator) {
        if (foto.ms <= ms) return ms <= foto.hasta ? foto : nil;
    }
    return nil;
}
@end

// Paneles no activadores. Solo la barra acepta teclado, para poder escribir sin
// convertirla en la ventana principal de la aplicación.
@interface T4PanelVoz : NSPanel
@property (nonatomic) BOOL teclado;
@end
@implementation T4PanelVoz
- (BOOL)canBecomeKeyWindow { return _teclado; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

static T4PanelVoz *panel(BOOL barra, NSRect r) {
    T4PanelVoz *p = [[T4PanelVoz alloc] initWithContentRect:r
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    p.teclado = barra;
    p.releasedWhenClosed = NO;
    p.hidesOnDeactivate = NO;
    p.floatingPanel = YES;
    p.becomesKeyOnlyIfNeeded = YES;
    p.movableByWindowBackground = barra;
    p.opaque = NO;
    p.hasShadow = barra;
    p.backgroundColor = NSColor.clearColor;
    p.level = NSStatusWindowLevel + (barra ? 1 : 0);
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    return p;
}

@interface T4Lienzo : NSView
@property (nonatomic) T4Herramienta herramienta;
@property (nonatomic, strong) NSMutableArray<T4Trazo *> *trazos;
@property (nonatomic, strong) T4Trazo *actual;
@property (copy) void (^cambio)(void);
@property (copy) void (^recortar)(CGRect);
@end

@implementation T4Lienzo
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)evento { (void)evento; return YES; }
- (void)resetCursorRects { [self addCursorRect:self.bounds cursor:NSCursor.crosshairCursor]; }
- (void)drawRect:(NSRect)r {
    (void)r;
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    CGContextClearRect(c, self.bounds);
    if (_herramienta == T4Recorte) {
        CGContextSetRGBFillColor(c, 0.01, 0.02, 0.05, 0.42);
        CGContextFillRect(c, self.bounds);
    } else {
        // Casi transparente para que el panel reciba el primer clic en toda el área.
        CGContextSetRGBFillColor(c, 0, 0, 0, 0.005);
        CGContextFillRect(c, self.bounds);
        CGContextSetRGBStrokeColor(c, 0.25, 0.85, 1, 0.9);
        CGContextSetLineWidth(c, 2);
        CGContextStrokeRect(c, CGRectInset(self.bounds, 1, 1));
    }
    for (T4Trazo *trazo in _trazos) [trazo pintar:c];
    [_actual pintar:c];
}
- (void)mouseDown:(NSEvent *)evento {
    if (!_herramienta || _trazos.count >= 64) return;
    _actual = [T4Trazo new];
    _actual.tipo = _herramienta;
    _actual.puntos = [NSMutableArray array];
    [self mouseDragged:evento];
    self.cambio();
}
- (void)mouseDragged:(NSEvent *)evento {
    if (!_actual) return;
    NSPoint p = [self convertPoint:evento.locationInWindow fromView:nil];
    p.x = MAX(0, MIN(p.x, self.bounds.size.width));
    p.y = MAX(0, MIN(p.y, self.bounds.size.height));
    NSMutableArray *puntos = _actual.puntos;
    if (_actual.tipo != T4Lapiz && puntos.count > 1) [puntos removeLastObject];
    if (puntos.count < 4096) [puntos addObject:[NSValue valueWithPoint:p]];
    self.needsDisplay = YES;
}
- (void)mouseUp:(NSEvent *)evento {
    if (!_actual) return;
    [self mouseDragged:evento];
    T4Trazo *trazo = _actual;
    _actual = nil;
    CGPoint a = trazo.puntos.firstObject.pointValue;
    if (trazo.tipo == T4Recorte) {
        CGRect r = entre(a, trazo.puntos.lastObject.pointValue);
        if (r.size.width >= 24 && r.size.height >= 24) self.recortar(r);
    } else {
        for (NSValue *v in trazo.puntos) {
            if (hypot(v.pointValue.x - a.x, v.pointValue.y - a.y) > 4) {
                [_trazos addObject:trazo];
                break;
            }
        }
    }
    self.needsDisplay = YES;
    self.cambio();
}
@end

// Una escala discreta muestra la amplitud real sin animar cuando no hay audio.
@interface T4NivelVoz : NSView
@property (nonatomic) NSInteger barras;
@end
@implementation T4NivelVoz
- (void)drawRect:(NSRect)r {
    (void)r;
    for (int i = 0; i < 8; i++) {
        [(i < _barras ? NSColor.systemGreenColor : NSColor.tertiaryLabelColor) setFill];
        CGFloat alto = 4 + 1.25 * i;
        [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(4*i, (16-alto)/2, 2.5, alto) xRadius:1.2 yRadius:1.2] fill];
    }
}
@end

@interface T4FondoVoz : NSView
@end

static NSColor *colorVoz(unsigned rgb) {
    return [NSColor colorWithSRGBRed:((rgb >> 16) & 255) / 255.0 green:((rgb >> 8) & 255) / 255.0
        blue:(rgb & 255) / 255.0 alpha:1];
}

// La barra externa usa las mismas superficies que el compositor de Blood.
@interface T4BotonVoz : NSButton
@property (nonatomic, strong) NSTrackingArea *zona;
@property (nonatomic) BOOL sobre;
@end
@implementation T4BotonVoz
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_zona) [self removeTrackingArea:_zona];
    _zona = [[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingActiveAlways | NSTrackingMouseEnteredAndExited | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:_zona];
}
- (void)mouseEntered:(NSEvent *)e { (void)e; _sobre = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)e { (void)e; _sobre = NO; self.needsDisplay = YES; }
- (void)drawRect:(NSRect)r {
    BOOL aceptar = self.action == @selector(terminar:) || (self.action == @selector(confirmar:) && self.tag == 1);
    if (aceptar || (_sobre && self.enabled) || self.state == NSControlStateValueOn) {
        CGFloat alpha = _sobre ? 0.14 : 0.09;
        BOOL grabando = self.action == @selector(grabar:) && self.state == NSControlStateValueOn;
        [[(grabando ? NSColor.systemRedColor : NSColor.labelColor) colorWithAlphaComponent:grabando ? 0.16 : alpha] setFill];
        CGFloat radio = NSWidth(self.bounds) == NSHeight(self.bounds) ? NSHeight(self.bounds) / 2 : 7;
        [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:radio yRadius:radio] fill];
    }
    [super drawRect:r];
}
@end
@implementation T4FondoVoz
- (BOOL)isFlipped { return YES; }
- (BOOL)mouseDownCanMoveWindow { return YES; }
@end

static NSTextField *etiqueta(NSView *padre, NSRect r, NSString *s, CGFloat tam, BOOL fuerte) {
    NSTextField *t = [NSTextField labelWithString:s];
    t.frame = r;
    t.font = [NSFont systemFontOfSize:tam weight:fuerte ? NSFontWeightSemibold : NSFontWeightRegular];
    t.textColor = fuerte ? NSColor.labelColor : NSColor.secondaryLabelColor;
    t.lineBreakMode = NSLineBreakByTruncatingTail;
    t.maximumNumberOfLines = 1;
    t.toolTip = s;
    [padre addSubview:t];
    return t;
}

static NSButton *boton(NSView *padre, NSRect r, NSString *texto, NSString *simbolo, NSString *ayuda, id destino, SEL accion) {
    NSButton *b = [[T4BotonVoz alloc] initWithFrame:r];
    b.target = destino;
    b.action = accion;
    b.title = texto;
    b.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    b.bordered = NO;
    b.contentTintColor = NSColor.secondaryLabelColor;
    b.toolTip = ayuda;
    b.accessibilityLabel = ayuda;
    if (simbolo) {
        b.image = [NSImage imageWithSystemSymbolName:simbolo accessibilityDescription:ayuda];
        b.symbolConfiguration = [NSImageSymbolConfiguration configurationWithPointSize:13 weight:NSFontWeightRegular];
        b.imagePosition = texto.length ? NSImageLeading : NSImageOnly;
        if (!b.image) { b.title = texto.length ? texto : ayuda; b.imagePosition = NSNoImage; }
    }
    [padre addSubview:b];
    return b;
}

static NSScrollView *lectura(NSView *padre, NSRect r) {
    NSScrollView *vista = [[NSScrollView alloc] initWithFrame:r];
    vista.hasVerticalScroller = YES;
    vista.drawsBackground = NO;
    vista.autohidesScrollers = YES;
    NSTextView *texto = [[NSTextView alloc] initWithFrame:(NSRect){NSZeroPoint, vista.contentSize}];
    texto.editable = NO;
    texto.drawsBackground = NO;
    texto.richText = NO;
    texto.font = [NSFont systemFontOfSize:13];
    texto.textColor = NSColor.labelColor;
    texto.textContainer.widthTracksTextView = YES;
    texto.verticallyResizable = YES;
    texto.autoresizingMask = NSViewWidthSizable;
    texto.maxSize = NSMakeSize(CGFLOAT_MAX, CGFLOAT_MAX);
    vista.documentView = texto;
    [padre addSubview:vista];
    return vista;
}

static void mostrarTexto(NSScrollView *vista, NSString *s, BOOL seguir) {
    NSTextView *t = vista.documentView;
    if ([t.string isEqual:s]) return;
    BOOL alPie = NSMaxY(vista.contentView.bounds) >= NSHeight(t.bounds) - 12;
    t.string = s;
    NSString *muestra = s.length > 800 ? [s substringToIndex:800] : s;
    NSRect texto = [muestra boundingRectWithSize:NSMakeSize(NSWidth(vista.frame) - 30, 150)
        options:NSStringDrawingUsesLineFragmentOrigin attributes:@{NSFontAttributeName:t.font}];
    [vista setFrameSize:NSMakeSize(NSWidth(vista.frame), MIN(seguir ? 128 : 90, MAX(23, ceil(NSHeight(texto)) + 8)))];
    [t.layoutManager ensureLayoutForTextContainer:t.textContainer];
    if (!seguir || alPie) [t scrollRangeToVisible:NSMakeRange(seguir ? s.length : 0, 0)];
}

static NSMutableArray<NSData *> *novedades;
static BOOL encolar(NSString *sesion, int64_t ms, NSDictionary *campos) {
    if (!novedades) novedades = [NSMutableArray array];
    NSMutableDictionary *d = [campos mutableCopy];
    d[@"sesion"] = sesion;
    d[@"ms"] = @(ms);
    NSData *json = [NSJSONSerialization dataWithJSONObject:d options:0 error:NULL];
    if (!json.length || json.length > 65536) return NO;
    if (novedades.count == 128) {
        [novedades removeObjectsInRange:NSMakeRange(0, 2)];
        encolar(sesion, ms, @{@"tipo":@"error", @"texto":@"Some voice events could not be delivered."});
    }
    [novedades addObject:json];
    return YES;
}

enum { ANCHO = 496 };
@interface T4Voz : NSObject <SCStreamOutput, SCStreamDelegate> {
    BOOL _reunion, _sistemaListo;
    SCStream *_sistema;
    T4Micro *_convertirSistema;
    T4Frases *_frasesSistema;
    NSString *_sesion;
    int64_t _inicio;
    BOOL _dictado, _sinMicro, _cerrada, _pausa, _terminando, _finMicro, _fin, _control, _listoMicro, _falloMicro;
    T4Carpeta *_carpeta;
    T4Micro *_micro;
    T4PanelVoz *_barra, *_panelTinta;
    T4Lienzo *_lienzo;
    NSTextField *_estadoMicro, *_agente, *_notas, *_entrada, *_aviso, *_destino;
    NSButton *_grabar;
    T4Video *_video;
    id _cuadro;
    BOOL _grabarAlCompartir, _guardandoVideo;
    NSUInteger _numeroVideo;
    NSButton *_pausar, *_compartir, *_foto, *_deshacer, *_controlar, *_aprobar, *_rechazar, *_listo, *_anotar, *_parar;
    BOOL _integrada, _oscuro, _ubicada;
    NSArray<NSButton *> *_herramientas;
    NSScrollView *_respuesta, *_pregunta, *_selector;
    NSString *_confirmacion, *_pedidoFF;
    NSArray *_opciones;
    BOOL _eligiendo, _comparte;
    T4Fuente *_fuente;
    T4Historial *_historial;
    T4Instante *_dibujo;
    NSString *_bloqueo;
    NSTimer *_intervalo, *_revelar, *_medir;
    T4NivelVoz *_nivel;
    dispatch_queue_t _imagenes;
    NSUInteger _guardando, _seleccion, _turno;
    BOOL _ocupada, _guardandoFF;
    NSMutableOrderedSet<NSString *> *_pedidos;
}
- (instancetype)initConOrden:(NSDictionary *)d;
- (void)abrir;
- (void)cerrar;
- (BOOL)orden:(NSDictionary *)d;
- (BOOL)emitir:(NSDictionary *)d;
- (void)actualizar;
- (void)soltarPantalla:(BOOL)olvidar;
- (void)capturar;
- (void)guardarTinta;
- (void)cambioTinta;
- (void)finalizar;
@end

@implementation T4Voz
- (instancetype)initConOrden:(NSDictionary *)d {
    if ((self = [super init])) {
        _inicio = reloj();
        _sesion = cadena(d[@"sesion"]);
        _dictado = [d[@"dictado"] boolValue];
        _reunion = [d[@"reunion"] boolValue];
        _sinMicro = [d[@"sinMicro"] boolValue];
        _integrada = [d[@"integrada"] boolValue];
        _oscuro = !d[@"oscuro"] || [d[@"oscuro"] boolValue];
        NSString *ruta = cadena(d[@"carpeta"]);
        // Blood puede haber creado solo el padre. Crear como máximo el directorio de esta sesión.
        if (ruta.isAbsolutePath && [ruta.lastPathComponent isEqual:_sesion] && ![ruta containsString:@"\0"])
            mkdir(ruta.fileSystemRepresentation, 0700);
        _carpeta = [[T4Carpeta alloc] initConRuta:ruta];
        if (!_carpeta) return nil;
        _imagenes = dispatch_queue_create("t4.voz.imagenes", DISPATCH_QUEUE_SERIAL);
        _historial = [T4Historial new];
        _pedidos = [NSMutableOrderedSet orderedSet];
    }
    return self;
}
- (int64_t)ms { return (reloj() - _inicio) / 16; }
- (BOOL)emitir:(NSDictionary *)d { return !_cerrada && encolar(_sesion, self.ms, d); }
- (BOOL)error:(NSString *)texto {
    if (!_cerrada) {
        _aviso.stringValue = texto;
        _aviso.toolTip = texto;
        [self actualizar];
        [self emitir:@{@"tipo":@"error", @"texto":texto}];
    }
    return NO;
}

- (void)aplicarTema {
    _barra.appearance = [NSAppearance appearanceNamed:_oscuro ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    CALayer *f = _barra.contentView.layer;
    f.backgroundColor = colorVoz(_oscuro ? 0x181a1f : 0xfcfcfd).CGColor;
    f.borderColor = colorVoz(_oscuro ? 0x30323b : 0xe0e2e8).CGColor;
    _agente.textColor = colorVoz(_oscuro ? 0x669fe8 : 0x2f62c4);
    _listo.contentTintColor = colorVoz(_oscuro ? 0xdfe2e8 : 0x23252b);
    if (_listoMicro && !_pausa) _estadoMicro.textColor = colorVoz(_oscuro ? 0x4cc38a : 0x1f7a56);
}

- (void)armarBarra {
    _barra = panel(YES, NSMakeRect(0,0,_dictado ? 286 : ANCHO,40));
    _barra.title = _dictado ? @"T4 Dictation" : @"T4 Voice";
    T4FondoVoz *f = [[T4FondoVoz alloc] initWithFrame:_barra.contentView.bounds];
    f.wantsLayer = YES;
    f.layer.cornerRadius = 12;
    f.layer.masksToBounds = YES;
    f.layer.borderWidth = 1;
    _barra.contentView = f;
    NSTextField *asa = etiqueta(f, NSMakeRect(9,10,15,19), @"⠿", 14, NO);
    asa.toolTip = @"Drag to move";
    _nivel = [[T4NivelVoz alloc] initWithFrame:NSMakeRect(27,12,32,16)];
    [f addSubview:_nivel];
    _estadoMicro = etiqueta(f, NSMakeRect(66,11,122,18), @"Starting…", 12, NO);
    _notas = etiqueta(f, NSMakeRect(192,11,82,18), @"", 12, NO);
    _notas.hidden = _dictado;
    _agente = etiqueta(f, NSMakeRect(12,0,472,18), @"", 12, NO);
    _entrada = [[NSTextField alloc] initWithFrame:NSMakeRect(13,44,434,23)];
    _entrada.placeholderString = _dictado ? @"Type a note" : @"Note or question";
    _entrada.font = [NSFont systemFontOfSize:13];
    _entrada.bordered = NO;
    _entrada.drawsBackground = NO;
    _entrada.focusRingType = NSFocusRingTypeNone;
    _entrada.target = self;
    _entrada.action = @selector(anotar:);
    _entrada.cell.sendsActionOnEndEditing = NO;
    [f addSubview:_entrada];
    _anotar = boton(f, NSMakeRect(458,37,28,28), @"", @"arrow.up", @"Add text (Return)", self, @selector(anotar:));
    if (!_dictado) {
        if (!_reunion)
            _grabar = boton(f, NSMakeRect(276,6,28,28), @"", @"record.circle", @"Record screen", self, @selector(grabar:));
        _compartir = boton(f, NSMakeRect(307,6,62,28), @"Share", nil, @"Choose what to share", self, @selector(compartir:));
        _foto = boton(f, NSMakeRect(8,70,28,28), @"", @"camera", @"Capture selection", self, @selector(fotografiar:));
        NSMutableArray *lapices = [NSMutableArray array];
        NSArray *iconos = @[@"pencil.tip", @"arrow.up.right", @"rectangle"];
        NSArray *ayudas = @[@"Draw freehand", @"Draw an arrow", @"Draw a box"];
        for (int i = 0; i < 3; i++) {
            NSButton *b = boton(f, NSMakeRect(40 + 32*i,70,28,28), @"", iconos[i], ayudas[i], self, @selector(dibujar:));
            b.tag = i + 1;
            [b setButtonType:NSButtonTypePushOnPushOff];
            [lapices addObject:b];
        }
        _herramientas = lapices;
        _deshacer = boton(f, NSMakeRect(136,70,28,28), @"", @"arrow.uturn.backward", @"Undo last stroke", self, @selector(deshacer:));
        _controlar = boton(f, NSMakeRect(368,70,120,28), @"Control off", @"cursorarrow", @"Request desktop control", self, @selector(controlar:));
        _destino = etiqueta(f, NSMakeRect(172,75,193,18), @"", 12, NO);
        _parar = boton(f, NSMakeRect(370,6,28,28), @"", @"stop.fill", @"Stop question or action", self, @selector(parar:));
    }
    CGFloat x = (_dictado ? 286 : ANCHO) - 96;
    _pausar = boton(f, NSMakeRect(x,6,28,28), @"", @"pause.fill", @"Pause recording", self, @selector(pausar:));
    boton(f, NSMakeRect(x+31,6,28,28), @"", @"xmark", @"Discard session", self, @selector(cancelar:));
    _listo = boton(f, NSMakeRect(x+62,6,28,28), @"", @"checkmark", _dictado ? @"Finish dictation" : @"Finish and add to draft", self, @selector(terminar:));
    [self aplicarTema];
    _aviso = etiqueta(f, NSMakeRect(15,0,466,36), @"", 12, NO);
    _aviso.maximumNumberOfLines = 2;
    _aviso.lineBreakMode = NSLineBreakByWordWrapping;
    _aviso.textColor = NSColor.systemOrangeColor;
    _respuesta = lectura(f, NSMakeRect(10,0,476,98));
    _pregunta = lectura(f, NSMakeRect(10,0,476,80));
    _aprobar = boton(f, NSMakeRect(383,0,102,31), @"Approve", nil, @"Approve this action", self, @selector(confirmar:));
    _aprobar.tag = 1;
    _aprobar.contentTintColor = NSColor.systemOrangeColor;
    _rechazar = boton(f, NSMakeRect(282,0,100,31), @"Cancel", nil, @"Decline this action", self, @selector(confirmar:));
    [self actualizar];
    NSRect espacio = (NSApp.mainWindow.screen ?: NSScreen.mainScreen).visibleFrame;
    [_barra setFrameOrigin:NSMakePoint(round(NSMidX(espacio)-NSWidth(_barra.frame)/2), NSMaxY(espacio)-NSHeight(_barra.frame)-8)];
    _ubicada = YES;
    [self actualizar];
}

- (void)actualizar {
    if (!_barra) return;
    _pausar.image = [NSImage imageWithSystemSymbolName:(_pausa ? @"play.fill" : @"pause.fill") accessibilityDescription:nil];
    _pausar.accessibilityLabel = _pausar.toolTip = _pausa ? @"Resume recording" : @"Pause recording";
    BOOL activa = _comparte && !_pausa && !_terminando && !_bloqueo;
    _compartir.title = _eligiendo ? @"Cancel" : _fuente ? @"End share" : @"Share…";
    _compartir.enabled = !_pausa && !_terminando;
    _compartir.accessibilityLabel = _compartir.toolTip = _eligiendo ? @"Cancel selection" : _fuente ? @"Stop sharing" : @"Choose what to share";
    BOOL grabando = _video && !_guardandoVideo;
    _grabar.enabled = !_pausa && !_terminando && !_guardandoVideo && !_eligiendo && (!_fuente || activa);
    _grabar.accessibilityLabel = _grabar.toolTip = grabando ? @"Stop recording" : _guardandoVideo ? @"Saving video…" : @"Record screen";
    _grabar.image = [NSImage imageWithSystemSymbolName:grabando ? @"stop.fill" : @"record.circle" accessibilityDescription:_grabar.toolTip];
    _grabar.state = grabando ? NSControlStateValueOn : NSControlStateValueOff;
    _grabar.contentTintColor = grabando ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
    _foto.enabled = activa;
    _deshacer.enabled = activa && _lienzo.trazos.count;
    _controlar.title = _control ? @"Control on" : @"Control off";
    _controlar.bezelColor = _control ? NSColor.systemOrangeColor : nil;
    _controlar.contentTintColor = _control ? NSColor.systemOrangeColor : nil;
    _controlar.enabled = _control || (activa && _fuente.ventana);
    _controlar.accessibilityLabel = _controlar.toolTip = _control ? @"Turn off desktop control" : _controlar.enabled
        ? @"Allow one confirmed click in this window. Press Escape twice to stop." : @"Share a single window to request desktop control";
    for (NSButton *b in _herramientas) {
        b.enabled = activa;
        b.state = b.tag == _lienzo.herramienta ? NSControlStateValueOn : NSControlStateValueOff;
        b.contentTintColor = b.state ? NSColor.systemTealColor : nil;
    }
    _destino.stringValue = _eligiendo ? (_lienzo.herramienta == T4Recorte ? @"Drag to select an area" : @"Choose a window, display or area") :
        _fuente ? [NSString stringWithFormat:@"%@ · %@", _pausa || _bloqueo ? @"Paused" : _comparte ? @"Sharing" : @"Checking", _fuente.nombre]
        : @"Screen sharing is off";
    _destino.toolTip = _fuente ? [_destino.stringValue stringByAppendingString:@"\nKeep private information out of view."] : _destino.stringValue;
    _destino.textColor = activa ? NSColor.systemGreenColor : NSColor.secondaryLabelColor;
    BOOL captura = _eligiendo || _fuente != nil;
    _foto.hidden = _deshacer.hidden = _controlar.hidden = _destino.hidden = !captura;
    for (NSButton *b in _herramientas) b.hidden = !captura;
    _parar.hidden = !_control && !_agente.stringValue.length;
    _entrada.hidden = _anotar.hidden = _dictado && !_falloMicro && !_entrada.stringValue.length;
    _agente.hidden = !_agente.stringValue.length;
    CGFloat y = captura ? 100 : _entrada.hidden ? 38 : 66;
    if (!_agente.hidden) { [_agente setFrameOrigin:NSMakePoint(12,y)]; y += 20; }
    _aviso.hidden = !_aviso.stringValue.length;
    if (!_aviso.hidden) { [_aviso setFrameOrigin:NSMakePoint(15,y)]; y += 38; }
    if (_selector) { [_selector setFrameOrigin:NSMakePoint(12,y)]; y += NSHeight(_selector.frame) + 5; }
    _pregunta.hidden = _aprobar.hidden = _rechazar.hidden = !_confirmacion;
    if (_confirmacion) {
        [_pregunta setFrameOrigin:NSMakePoint(10,y)];
        y += NSHeight(_pregunta.frame) + 3;
        [_aprobar setFrameOrigin:NSMakePoint(383,y)];
        [_rechazar setFrameOrigin:NSMakePoint(282,y)];
        y += 35;
    }
    _respuesta.hidden = ![(NSTextView *)_respuesta.documentView string].length;
    if (!_respuesta.hidden) { [_respuesta setFrameOrigin:NSMakePoint(10,y)]; y += NSHeight(_respuesta.frame) + 4; }
    NSRect rect = _barra.frame;
    BOOL pequena = _dictado && y == 38;
    CGFloat arriba = NSMaxY(rect);
    rect.size = NSMakeSize(pequena ? 286 : ANCHO, y + (pequena ? 2 : 5));
    _barra.contentView.layer.cornerRadius = pequena ? 20 : 12;
    rect.origin.y = arriba - NSHeight(rect);
    NSRect tope = (_barra.screen ?: NSScreen.mainScreen).visibleFrame;
    rect = t4_en_pantalla(rect, tope, rect.size);
    if (!NSEqualRects(rect, _barra.frame)) [_barra setFrame:rect display:YES];
    // En T4 la sesión ya tiene controles dentro del compositor. La selección
    // de fuente y las aprobaciones físicas siguen juntas en la barra nativa.
    BOOL mostrar = !_integrada || captura || _confirmacion || _entrada.stringValue.length;
    if (_ubicada && !_cerrada && !_terminando && mostrar && !_barra.visible) [_barra orderFrontRegardless];
    if (!mostrar && _barra.visible) [_barra orderOut:nil];
}

- (void)iniciarMicro {
    if (_sinMicro) {
        _estadoMicro.stringValue = @"Microphone off";
        _estadoMicro.textColor = NSColor.secondaryLabelColor;
        return;
    }
    if (_cerrada || _pausa || _terminando) return;
    _listoMicro = NO;
    if (_falloMicro) { _aviso.stringValue = @""; [self actualizar]; }
    _falloMicro = NO;
    _estadoMicro.stringValue = @"Starting microphone…";
    _estadoMicro.textColor = NSColor.labelColor;
    if (!cadena([NSBundle.mainBundle objectForInfoDictionaryKey:@"NSMicrophoneUsageDescription"]).length) {
        _falloMicro = YES;
        _estadoMicro.stringValue = @"Microphone unavailable";
        [self error:@"Open the packaged T4 app to use the microphone. You can still type."];
        return;
    }
    AVAuthorizationStatus acceso = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    if (acceso == AVAuthorizationStatusNotDetermined) {
        __weak T4Voz *debil = self;
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL concedido) {
            (void)concedido;
            dispatch_async(dispatch_get_main_queue(), ^{ [debil iniciarMicro]; });
        }];
    } else if (acceso == AVAuthorizationStatusAuthorized) {
        [_micro iniciar];
    } else {
        _falloMicro = YES;
        _estadoMicro.stringValue = @"Microphone off";
        [self error:@"Allow T4 in Privacy & Security → Microphone, or type a note."];
    }
}

- (void)iniciarSistema {
    if (@available(macOS 13.0, *)) {
        __weak T4Voz *debil = self;
        [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
            completionHandler:^(SCShareableContent *contenido, NSError *fallo) {
            dispatch_async(dispatch_get_main_queue(), ^{
                T4Voz *v = debil;
                if (!v || v->_cerrada || v->_terminando || v->_sistema) return;
                SCDisplay *pantalla = contenido.displays.firstObject;
                if (fallo || !pantalla) { [v error:@"System audio unavailable. Check Screen & System Audio Recording permission."]; return; }
                SCStreamConfiguration *c = [SCStreamConfiguration new];
                c.capturesAudio = YES;
                c.excludesCurrentProcessAudio = YES;
                c.channelCount = 1;
                c.sampleRate = 16000;
                SCContentFilter *f = [[SCContentFilter alloc] initWithDisplay:pantalla excludingWindows:@[]];
                SCStream *flujo = [[SCStream alloc] initWithFilter:f configuration:c delegate:v];
                if (![flujo addStreamOutput:v type:SCStreamOutputTypeAudio sampleHandlerQueue:dispatch_get_main_queue() error:nil]) {
                    [v error:@"Cannot attach system audio."]; return;
                }
                v->_convertirSistema = [T4Micro new];
                v->_frasesSistema = [T4Frases new];
                v->_frasesSistema.frase = ^(NSData *pcm, int64_t desde) {
                    T4Voz *activo = debil;
                    if (!activo || activo->_cerrada) return;
                    NSString *ruta = [activo->_carpeta guardar:pcm extension:@"pcm"];
                    if (ruta) [activo emitir:@{@"tipo":@"audio", @"canal":@"sistema", @"desde":@(desde), @"ruta":ruta}];
                    else [activo error:@"Cannot save system audio."];
                };
                v->_sistema = flujo;
                [flujo startCaptureWithCompletionHandler:^(NSError *error) {
                    if (error) dispatch_async(dispatch_get_main_queue(), ^{
                        T4Voz *activo = debil;
                        if (activo && activo->_sistema == flujo) [activo error:@"Cannot start system audio."];
                    });
                }];
            });
        }];
    } else [self error:@"System audio requires macOS 13 or later."];
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)buffer ofType:(SCStreamOutputType)tipo API_AVAILABLE(macos(13.0)) {
    if (stream != _sistema || tipo != SCStreamOutputTypeAudio || !CMSampleBufferDataIsReady(buffer)) return;
    CMAudioFormatDescriptionRef formato = CMSampleBufferGetFormatDescription(buffer);
    NSData *pcm = formato ? [_convertirSistema pcm16:buffer formato:formato] : nil;
    if (!pcm.length) return;
    if (!_sistemaListo) { _sistemaListo = YES; [self emitir:@{@"tipo":@"listoSistema"}]; }
    int64_t n = (int64_t)pcm.length / 2;
    [_frasesSistema recibir:pcm.bytes cantidad:n desde:MAX(0, reloj() - _inicio - n)];
}
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    (void)error;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_sistema == stream) [self error:@"System audio stopped."];
    });
}
- (void)pararSistema:(BOOL)guardar {
    SCStream *flujo = _sistema;
    _sistema = nil;
    if (guardar) [_frasesSistema vaciar];
    _frasesSistema = nil;
    _convertirSistema = nil;
    [flujo stopCaptureWithCompletionHandler:nil];
}
- (void)recibirMicro:(NSDictionary *)d {
    if (_cerrada) return;
    if ([d[@"tipo"] isEqual:@"listoMicro"]) {
        if (_pausa || _terminando) return;
        _falloMicro = NO;
        _listoMicro = YES;
        if (_reunion && !_sistema) [self iniciarSistema];
        _estadoMicro.stringValue = @"Listening";
        _estadoMicro.textColor = colorVoz(_oscuro ? 0x4cc38a : 0x1f7a56);
    } else if ([d[@"tipo"] isEqual:@"error"]) {
        _listoMicro = NO;
        _falloMicro = YES;
        _estadoMicro.stringValue = @"Microphone error";
        _estadoMicro.textColor = NSColor.systemOrangeColor;
        [self error:d[@"texto"]];
        return;
    }
    [self emitir:d];
}

- (void)abrir {
    [self armarBarra];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(cancelar:)
        name:NSWindowWillCloseNotification object:_barra];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(cambiaronPantallas:)
        name:NSApplicationDidChangeScreenParametersNotification object:nil];
    _micro = [T4Micro new];
    _micro.inicio = _inicio;
    _micro.carpeta = _carpeta;
    __weak T4Voz *debil = self;
    _micro.evento = ^(NSDictionary *d) { [debil recibirMicro:d]; };
    if (!_sinMicro) {
        _medir = [NSTimer scheduledTimerWithTimeInterval:0.075 repeats:YES block:^(NSTimer *timer) {
            (void)timer;
            T4Voz *v = debil;
            if (!v) return;
            if (v->_listoMicro && !v->_pausa && reloj() - v->_micro.ultima > 48000) {
                [v->_micro detener:YES alTerminar:nil];
                [v recibirMicro:@{@"tipo":@"error", @"texto":@"Microphone stopped. Pause and resume to reconnect, or type a note."}];
            }
            NSInteger nivel = v->_pausa ? 0 : lround(8 * v->_micro.nivel);
            if (v->_integrada && v->_listoMicro && !v->_pausa && novedades.count < 4) {
                [v emitir:@{@"tipo":@"nivel", @"valor":@(lround(16 * v->_micro.nivel))}];
            }
            if (nivel != v->_nivel.barras) {
                v->_nivel.barras = nivel;
                v->_nivel.needsDisplay = YES;
            }
        }];
    }
    [self iniciarMicro];
}

// El selector forma parte del panel. No hay un runModal que detenga el sondeo de Blood.
- (void)ofrecer:(SCShareableContent *)contenido {
    NSMutableArray *opciones = [NSMutableArray array];
    NSMutableArray *nombres = [NSMutableArray array];
    NSMutableArray *propias = [NSMutableArray array];
    SCRunningApplication *t4 = nil;
    for (SCRunningApplication *app in contenido.applications) if (app.processID == getpid()) t4 = app;
    for (SCWindow *v in contenido.windows) {
        if (v.owningApplication.processID == getpid() && v.windowLayer == 0 && v.windowID != _barra.windowNumber)
            [propias addObject:v];
    }
    // Excluir por proceso también cubre la superposición de dibujo que aún no existe.
    // Solo se reponen las ventanas normales de T4 presentes al hacer la selección.
    if (t4) for (SCDisplay *pantalla in contenido.displays) {
        NSString *nombre = [NSString stringWithFormat:@"Display %ld", (long)[contenido.displays indexOfObject:pantalla]+1];
        for (NSScreen *s in NSScreen.screens)
            if ([s.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == pantalla.displayID) nombre = s.localizedName;
        for (int area = 1; area >= 0; area--) {
            T4Fuente *f = [T4Fuente new];
            f.filtro = [[SCContentFilter alloc] initWithDisplay:pantalla excludingApplications:@[t4] exceptingWindows:propias];
            f.pantalla = pantalla.displayID;
            f.monitor = CGDisplayBounds(pantalla.displayID);
            f.zona = area ? CGRectZero : f.monitor;
            f.nombre = area ? [@"Area · " stringByAppendingString:nombre] : nombre;
            [nombres addObject:[NSString stringWithFormat:@"%@   %@", area ? @"Select area on" : @"Entire display ·", nombre]];
            [opciones addObject:f];
        }
    }
    for (SCWindow *v in contenido.windows) {
        SCRunningApplication *app = v.owningApplication;
        if (!app || !v.isOnScreen || v.windowLayer != 0 || v.windowID == _barra.windowNumber ||
            v.frame.size.width < 32 || v.frame.size.height < 32 || esGestor(app.applicationName, app.bundleIdentifier)) continue;
        T4Fuente *f = [T4Fuente new];
        f.filtro = [[SCContentFilter alloc] initWithDesktopIndependentWindow:v];
        f.ventana = v.windowID;
        f.pid = app.processID;
        f.nombre = v.title.length ? [NSString stringWithFormat:@"%@ · %@", app.applicationName, v.title] : app.applicationName;
        [opciones addObject:f];
        [nombres addObject:f.nombre ?: @"Window"];
        if (opciones.count >= 128) break;
    }
    if (!opciones.count) {
        [self soltarPantalla:YES];
        [self error:@"No shareable windows found."];
        return;
    }
    _opciones = opciones;
    _aviso.stringValue = @"Keep private information out of view.";
    _aviso.toolTip = _aviso.stringValue;
    _selector = [[NSScrollView alloc] initWithFrame:NSMakeRect(12,0,472,MIN(180, opciones.count * 30))];
    _selector.hasVerticalScroller = YES;
    _selector.drawsBackground = NO;
    NSView *filas = [[NSView alloc] initWithFrame:NSMakeRect(0,0,452,30*opciones.count)];
    for (NSUInteger i = 0; i < opciones.count; i++) {
        NSButton *b = boton(filas, NSMakeRect(0,30*(opciones.count-1-i),452,30), nombres[i], nil, nombres[i], self, @selector(elegir:));
        b.tag = (NSInteger)i;
        b.alignment = NSTextAlignmentLeft;
        b.cell.lineBreakMode = NSLineBreakByTruncatingTail;
    }
    _selector.documentView = filas;
    [filas scrollPoint:NSMakePoint(0, NSHeight(filas.frame))];
    [_barra.contentView addSubview:_selector];
    [self actualizar];
}
- (void)compartir:(id)sender {
    (void)sender;
    if (_dictado || _terminando || _pausa) return;
    if (_eligiendo || _fuente) { [self guardarTinta]; [self soltarPantalla:YES]; return; }
    _eligiendo = YES;
    _aviso.stringValue = @"";
    [self actualizar];
    NSUInteger seleccion = ++_seleccion;
    __weak T4Voz *debil = self;
    dispatch_async(_imagenes, ^{
        [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
            completionHandler:^(SCShareableContent *contenido, NSError *error) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    T4Voz *voz = debil;
                    if (!voz || seleccion != voz->_seleccion) return;
                    if (error || !contenido) {
                        [voz soltarPantalla:YES];
                        [voz error:@"Allow T4 in Privacy & Security → Screen & System Audio Recording to share."];
                    } else [voz ofrecer:contenido];
                });
            }];
    });
}
- (void)ubicarLienzo:(CGRect)r {
    NSRect marco = NSMakeRect(r.origin.x, NSMaxY(NSScreen.screens.firstObject.frame)-CGRectGetMaxY(r), r.size.width, r.size.height);
    [_panelTinta setFrame:marco display:YES];
    if (!_panelTinta.isVisible) [_panelTinta orderFrontRegardless];
}
- (void)ritmoFotos {
    [_intervalo invalidate];
    __weak T4Voz *debil = self;
    _intervalo = [NSTimer timerWithTimeInterval:_video && !_guardandoVideo ? 0.1 : 0.35 repeats:YES block:^(NSTimer *timer) {
        (void)timer;
        [debil capturar];
    }];
    [NSRunLoop.mainRunLoop addTimer:_intervalo forMode:NSRunLoopCommonModes];
}

- (void)detenerVideo {
    _grabarAlCompartir = NO;
    T4Video *video = _video;
    if (!video || _guardandoVideo) return;
    _guardandoVideo = YES;
    int64_t duracion = MAX(100, self.ms - video.inicio);
    if (_intervalo) [self ritmoFotos];
    [self actualizar];
    dispatch_async(_imagenes, ^{
        [video terminar:duracion completo:^(BOOL ok) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self->_cerrada || self->_video != video) {
                    unlink(video.ruta.fileSystemRepresentation);
                    return;
                }
                self->_video = nil;
                self->_guardandoVideo = NO;
                if (ok) [self emitir:@{@"tipo":@"video", @"ruta":video.ruta, @"duracionMs":@(duracion), @"mime":@"video/mp4"}];
                else [self error:@"Could not save the video. Check available disk space."];
                [self actualizar];
                [self finalizar];
            });
        }];
    });
}

- (void)cuadroVideo:(int64_t)ms {
    T4Video *video = _video;
    id cuadro = _cuadro;
    if (!video || _guardandoVideo || !cuadro) return;
    dispatch_async(_imagenes, ^{
        if (![video agregar:(__bridge CGImageRef)cuadro ms:ms])
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self->_video == video) [self detenerVideo];
            });
    });
}

- (void)grabar:(id)sender {
    (void)sender;
    if (_dictado || _reunion || _cerrada || _pausa || _terminando || _guardandoVideo || _eligiendo) return;
    if (_video) { [self detenerVideo]; return; }
    if (!_fuente) {
        _grabarAlCompartir = YES;
        [self compartir:nil];
        return;
    }
    if (!_comparte || _bloqueo || !_cuadro) return;
    _grabarAlCompartir = NO;
    _video = [T4Video new];
    _video.inicio = self.ms;
    NSString *nombre = [NSString stringWithFormat:@"clip-%lu.mp4", (unsigned long)++_numeroVideo];
    _video.ruta = [_carpeta.ruta stringByAppendingPathComponent:nombre];
    [self cuadroVideo:0];
    [self ritmoFotos];
    [self actualizar];
}
- (void)empezarFotos {
    _eligiendo = NO;
    _lienzo.herramienta = T4Puntero;
    [_panelTinta orderOut:nil];
    _panelTinta.ignoresMouseEvents = YES;
    [self ritmoFotos];
    [self actualizar];
    [self capturar];
}
- (void)elegir:(NSButton *)b {
    if (!_eligiendo || (NSUInteger)b.tag >= _opciones.count) return;
    _fuente = _opciones[b.tag];
    _aviso.stringValue = @"";
    _opciones = nil;
    [_selector removeFromSuperview];
    _selector = nil;
    _panelTinta = panel(NO, NSMakeRect(0,0,1,1));
    _lienzo = [[T4Lienzo alloc] initWithFrame:_panelTinta.contentView.bounds];
    _lienzo.trazos = [NSMutableArray array];
    _panelTinta.contentView = _lienzo;
    __weak T4Voz *debil = self;
    _lienzo.cambio = ^{ [debil cambioTinta]; };
    _lienzo.recortar = ^(CGRect r) {
        T4Voz *voz = debil;
        if (!voz || !voz->_eligiendo) return;
        CGRect monitor = voz->_fuente.monitor;
        // Redondear hacia adentro para no sumar una fila o una columna ajena.
        CGFloat x = ceil(r.origin.x), y = ceil(r.origin.y);
        voz->_fuente.zona = CGRectMake(monitor.origin.x + x, monitor.origin.y + y,
            floor(CGRectGetMaxX(r))-x, floor(CGRectGetMaxY(r))-y);
        [voz empezarFotos];
    };
    if (_fuente.pantalla && CGRectIsEmpty(_fuente.zona)) {
        _lienzo.herramienta = T4Recorte;
        [self ubicarLienzo:_fuente.monitor];
        [self actualizar];
    } else [self empezarFotos];
}

- (void)devolver:(T4Instante *)foto ruta:(NSString *)ruta pedido:(NSString *)pedido {
    NSMutableDictionary *d = [@{@"tipo":@"foto", @"pedido":pedido, @"barra":@(MAX(0, _barra.windowNumber)),
        @"ventana":@(foto.ventana), @"ancho":@(foto.ventana ? lround(foto.marco.size.width) : 0),
        @"alto":@(foto.ventana ? lround(foto.marco.size.height) : 0)} mutableCopy];
    if (ruta) d[@"ruta"] = ruta;
    [self emitir:d];
}
- (void)guardar:(T4Instante *)foto pedido:(NSString *)pedido tinta:(NSArray *)trazos {
    BOOL ff = [pedido hasPrefix:@"ff-"];
    if (!foto || _guardando >= 8 || (ff && !foto.ventana)) {
        if (ff) _pedidoFF = nil;
        if (pedido.length) [self devolver:nil ruta:nil pedido:pedido];
        else [self error:@"No recent image. Check the shared window and try again."];
        return;
    }
    if (ff) _guardandoFF = YES;
    _guardando++;
    foto.usada = YES;
    T4Carpeta *carpeta = _carpeta;
    NSUInteger seleccion = _seleccion;
    dispatch_async(_imagenes, ^{
        NSData *datos = [foto pngConTrazos:trazos marcar:pedido.length && !ff];
        NSString *ruta = [carpeta guardar:datos extension:@"png"];
        dispatch_async(dispatch_get_main_queue(), ^{
            self->_guardando--;
            if (ff) self->_guardandoFF = NO;
            BOOL vigente = !self->_cerrada && (!ff || (seleccion == self->_seleccion &&
                !self->_pausa && !self->_terminando && !self->_bloqueo && [self->_pedidoFF isEqual:pedido]));
            if (ff && [self->_pedidoFF isEqual:pedido]) self->_pedidoFF = nil;
            if (!vigente) {
                if (ruta) dispatch_async(self->_imagenes, ^{ unlink(ruta.fileSystemRepresentation); });
            } else if (ruta && !pedido.length && seleccion != self->_seleccion) {
                // El guardado termina después del cambio de ventana. La marca
                // sigue en el borrador local y no se ofrece al agente lateral.
                [self emitir:@{@"tipo":@"foto", @"ruta":ruta, @"otraFuente":@YES}];
            } else if (ruta) {
                [self devolver:foto ruta:ruta pedido:pedido];
            } else {
                foto.usada = NO;
                if (pedido.length) [self devolver:nil ruta:nil pedido:pedido];
                [self error:@"Could not save the screenshot."];
            }
            [self finalizar];
        });
    });
}

- (void)anularFF {
    if (_pedidoFF) [self devolver:nil ruta:nil pedido:_pedidoFF];
    _pedidoFF = nil;
    _confirmacion = nil;
}
- (void)ocultarTinta {
    [_revelar invalidate];
    _revelar = nil;
    _dibujo = nil;
    _lienzo.actual = nil;
    [_lienzo.trazos removeAllObjects];
    _lienzo.herramienta = T4Puntero;
    [_panelTinta orderOut:nil];
}
- (void)soltarPantalla:(BOOL)olvidar {
    [self detenerVideo];
    _cuadro = nil;
    _seleccion++;
    _turno++;
    _ocupada = NO;
    [_intervalo invalidate];
    _intervalo = nil;
    _eligiendo = NO;
    if (_selector || _bloqueo) _aviso.stringValue = @"";
    [_selector removeFromSuperview];
    _selector = nil;
    _opciones = nil;
    [self ocultarTinta];
    [_panelTinta close];
    _panelTinta = nil;
    _lienzo = nil;
    _fuente.cancelada = YES;
    _fuente = nil;
    _bloqueo = nil;
    if (olvidar) _historial = [T4Historial new];
    else _historial.fotos.lastObject.hasta = MIN(self.ms, _historial.fotos.lastObject.hasta);
    [self anularFF];
    if (_comparte) [self emitir:@{@"tipo":@"pantalla", @"si":@NO, @"alTerminar":@(_terminando && !olvidar)}];
    _comparte = NO;
    [self actualizar];
}

// Una sola solicitud a ScreenCaptureKit en vuelo. El semáforo espera en la cola de
// imágenes y tiene plazo aun si el sistema no devuelve la llamada.
- (NSString *)leer:(T4Fuente *)fuente en:(T4Instante *)foto {
    CGRect marco = fuente.marco;
    SCStreamConfiguration *c = ajustes(fuente, marco);
    if (!c || fuente.cancelada) return @"Sharing paused. Check the selection or close private windows.";
    NSString *error = foto.guia ? revisarFoco(fuente.pid, marco, YES) : nil;
    if (error || fuente.cancelada) return error ?: privado;
    dispatch_semaphore_t lista = dispatch_semaphore_create(0);
    __block id objeto = nil;
    foto.ms = self.ms;
    CGEventRef cursor = CGEventCreate(NULL);
    foto.puntero = cursor ? CGEventGetLocation(cursor) : CGPointMake(-CGFLOAT_MAX,-CGFLOAT_MAX);
    if (cursor) CFRelease(cursor);
    [SCScreenshotManager captureImageWithFilter:fuente.filtro configuration:c
        completionHandler:^(CGImageRef imagen, NSError *fallo) {
            if (imagen && !fallo) objeto = CFBridgingRelease(CGImageRetain(imagen));
            dispatch_semaphore_signal(lista);
        }];
    if (dispatch_semaphore_wait(lista, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) || !objeto)
        return @"Screen capture failed. Check recording access and the shared window.";
    CGImageRef imagen = (__bridge CGImageRef)objeto;
    if (CGImageGetWidth(imagen) != c.width || CGImageGetHeight(imagen) != c.height ||
        !CGRectEqualToRect(marco, fuente.marco)) return @"Selection changed. Waiting for a stable image.";
    error = foto.guia ? revisarFoco(fuente.pid, marco, NO) : nil;
    if (error || fuente.cancelada) return error ?: privado;
    foto.marco = marco;
    foto.ventana = fuente.ventana;
    if (foto.guia) foto.png = codificar(imagen, YES);
    else {
        foto.cuadro = objeto;
        foto.jpeg = codificar(imagen, NO);
    }
    return foto.png || foto.jpeg ? nil : @"Could not prepare the screenshot.";
}

- (void)capturar {
    if (_ocupada || _guardandoFF || _cerrada || _terminando || _pausa || !_fuente || _eligiendo) return;
    _ocupada = YES;
    T4Fuente *fuente = _fuente;
    NSUInteger turno = _turno;
    NSString *pedido = _pedidoFF;
    T4Instante *foto = [T4Instante new];
    foto.guia = pedido != nil;
    if (!foto.guia) foto.tinta = _lienzo.trazos;
    dispatch_async(_imagenes, ^{
        NSString *error = [self leer:fuente en:foto];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (turno != self->_turno || fuente != self->_fuente) return;
            self->_ocupada = NO;
            if (pedido && ![pedido isEqual:self->_pedidoFF]) return;
            if (error) {
                if (pedido) {
                    [self anularFF];
                    [self error:[error isEqual:sinAX] ? sinAX : @"Cannot verify the shared window and its private fields. No image was sent."];
                    return;
                }
                if (![self->_bloqueo isEqual:error]) {
                    [self detenerVideo];
                    self->_cuadro = nil;
                    self->_bloqueo = error;
                    [self ocultarTinta];
                    self->_historial.fotos.lastObject.hasta = MIN(self.ms, self->_historial.fotos.lastObject.hasta);
                    if (self->_comparte) [self emitir:@{@"tipo":@"pantalla", @"si":@NO}];
                    self->_comparte = NO;
                    [self anularFF];
                    [self error:error];
                }
                return;
            }
            if (self->_bloqueo) self->_aviso.stringValue = @"";
            self->_bloqueo = nil;
            if (!self->_comparte) {
                self->_comparte = YES;
                [self emitir:@{@"tipo":@"pantalla", @"si":@YES}];
                [self actualizar];
            }
            T4Instante *anterior = self->_historial.fotos.lastObject;
            if (self->_lienzo.herramienta && !CGRectEqualToRect(anterior.marco, foto.marco)) {
                [self guardarTinta];
                [self ocultarTinta];
                foto.tinta = nil;
                [self actualizar];
            }
            if (pedido) {
                [self guardar:foto pedido:pedido tinta:nil];
            } else {
                self->_cuadro = foto.cuadro;
                foto.cuadro = nil;
                if (self->_grabarAlCompartir) [self grabar:nil];
                else if (self->_video) [self cuadroVideo:foto.ms - self->_video.inicio];
                [self->_historial agregar:foto];
                if (self->_pedidoFF) [self capturar];
            }
        });
    });
}

- (void)pedirFoto:(NSString *)pedido ms:(int64_t)ms {
    if ([_pedidos containsObject:pedido]) { [self devolver:nil ruta:nil pedido:pedido]; return; }
    [_pedidos addObject:pedido];
    if (_pedidos.count > 256) [_pedidos removeObjectAtIndex:0];
    if ([pedido hasPrefix:@"ff-"]) {
        if (_pedidoFF || !_comparte || !_fuente.ventana || _pausa || _terminando || _bloqueo) {
            [self devolver:nil ruta:nil pedido:pedido];
            return;
        }
        _pedidoFF = pedido;
        [self capturar];
        return;
    }
    T4Instante *foto = ms <= self.ms ? [_historial en:ms] : nil;
    if (foto.usada) foto = nil;
    if (foto) for (T4Instante *otra in _historial.fotos.reverseObjectEnumerator) {
        if (!otra.usada || llabs(otra.ms - foto.ms) > 2500 || !CGRectEqualToRect(otra.marco, foto.marco)) continue;
        if (hypot(otra.puntero.x-foto.puntero.x, otra.puntero.y-foto.puntero.y) < 8 &&
            [otra.jpeg isEqual:foto.jpeg] && (otra.tinta == foto.tinta || [otra.tinta isEqual:foto.tinta])) {
            foto = nil; break;
        }
    }
    [self guardar:foto pedido:pedido tinta:foto.tinta];
}

- (void)dibujar:(NSButton *)sender {
    T4Instante *foto = [_historial en:self.ms];
    if (!_comparte || _pausa || !foto || _terminando) return;
    if (_lienzo.herramienta == sender.tag) {
        [self guardarTinta];
        [self ocultarTinta];
    } else {
        _lienzo.herramienta = sender.tag;
        _panelTinta.ignoresMouseEvents = NO;
        [self ubicarLienzo:foto.marco];
        _lienzo.needsDisplay = YES;
    }
    [self actualizar];
}
- (void)cambioTinta {
    [_revelar invalidate];
    _revelar = nil;
    if (_lienzo.trazos.count && !_lienzo.actual) {
        _dibujo = [_historial en:self.ms];
        __weak T4Voz *debil = self;
        _revelar = [NSTimer scheduledTimerWithTimeInterval:1.35 repeats:NO block:^(NSTimer *timer) {
            (void)timer;
            [debil guardarTinta];
        }];
    }
    [self actualizar];
}
- (void)deshacer:(id)sender {
    (void)sender;
    [_lienzo.trazos removeLastObject];
    _lienzo.needsDisplay = YES;
    [self cambioTinta];
}
- (void)guardarTinta {
    if (!_lienzo.trazos.count) return;
    [_revelar invalidate];
    _revelar = nil;
    [self guardar:_dibujo pedido:@"" tinta:[_lienzo.trazos copy]];
    _dibujo = nil;
    [_lienzo.trazos removeAllObjects];
    _lienzo.needsDisplay = YES;
    [self actualizar];
}
- (void)fotografiar:(id)sender {
    (void)sender;
    if (_lienzo.trazos.count) [self guardarTinta];
    else if (_comparte && !_pausa && !_terminando) [self guardar:[_historial en:self.ms] pedido:@"" tinta:nil];
}

- (BOOL)enviarTexto {
    NSString *texto = [_entrada.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!texto.length) return YES;
    if (![self emitir:@{@"tipo":@"nota", @"texto":texto}]) return [self error:@"Please split this note into shorter parts."];
    _entrada.stringValue = @"";
    return YES;
}
- (void)anotar:(id)sender { (void)sender; if (!_terminando) [self enviarTexto]; }
- (void)controlar:(id)sender {
    (void)sender;
    if (_dictado || _terminando || (!_control && (!_comparte || !_fuente.ventana || _pausa))) return;
    if (_control) [self anularFF];
    [self emitir:@{@"tipo":@"control", @"si":@(!_control)}];
    [self actualizar];
}
- (void)confirmar:(NSButton *)boton {
    if (!_confirmacion || _terminando || _pausa) return;
    [self emitir:@{@"tipo":@"confirmado", @"si":@(boton == _aprobar), @"pedido":_confirmacion}];
    _confirmacion = nil;
    [self actualizar];
}
- (void)parar:(id)sender {
    (void)sender;
    [self anularFF];
    [self emitir:@{@"tipo":@"parar"}];
    [self actualizar];
}

- (void)pausa:(BOOL)si {
    if (_pausa == si || _terminando) return;
    _pausa = si;
    if (si) {
        [self detenerVideo];
        _cuadro = nil;
        [self guardarTinta];
        if (_eligiendo) [self soltarPantalla:YES];
        [self ocultarTinta];
        [self anularFF];
        _turno++;
        _ocupada = NO;
        _fuente.cancelada = YES;
        if (_comparte) [self emitir:@{@"tipo":@"pantalla", @"si":@NO}];
        _comparte = NO;
        _historial.fotos.lastObject.hasta = MIN(self.ms, _historial.fotos.lastObject.hasta);
        [_micro detener:YES alTerminar:nil];
        _estadoMicro.stringValue = @"Paused";
        _estadoMicro.textColor = NSColor.systemOrangeColor;
    } else {
        _fuente.cancelada = NO;
        [self iniciarMicro];
        [self capturar];
    }
    [self emitir:@{@"tipo":@"pausa", @"si":@(si)}];
    [self actualizar];
}
- (void)pausar:(id)sender { (void)sender; [self pausa:!_pausa]; }
- (void)cancelar:(id)sender {
    if (_cerrada) return;
    if ([sender isKindOfClass:NSNotification.class]) _barra = nil;
    [novedades removeAllObjects];
    [self emitir:@{@"tipo":@"cancelar"}];
    [self cerrar];
}
- (void)finalizar {
    if (!_terminando || !_finMicro || _guardando || _video || _fin || _cerrada) return;
    _fin = YES;
    [self emitir:@{@"tipo":@"fin"}];
}
- (void)terminar:(id)sender {
    (void)sender;
    if (_terminando || ![self enviarTexto]) return;
    _terminando = YES;
    [self pararSistema:YES];
    [_medir invalidate];
    [self guardarTinta];
    [self soltarPantalla:NO];
    [_barra orderOut:nil];
    [_micro detener:YES alTerminar:^{
        self->_finMicro = YES;
        [self finalizar];
    }];
}
- (void)cambiaronPantallas:(NSNotification *)n {
    (void)n;
    if (_cerrada || _terminando || !_barra) return;
    // Un monitor o recorte que perdió su geometría ya no es la fuente elegida.
    if (_fuente.pantalla && (!CGDisplayIsActive(_fuente.pantalla) ||
        !CGRectEqualToRect(CGDisplayBounds(_fuente.pantalla), _fuente.monitor))) {
        [self soltarPantalla:YES];
        [self error:@"The display changed. Choose a screen or window to share again."];
    }
    NSRect zona = (_barra.screen ?: NSScreen.mainScreen).visibleFrame;
    NSRect r = t4_en_pantalla(_barra.frame, zona, _barra.frame.size);
    if (!NSEqualRects(r, _barra.frame)) [_barra setFrame:r display:YES];
}
- (void)cerrar {
    if (_cerrada) return;
    _cerrada = YES;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    T4Video *video = _video;
    _video = nil;
    if (video) dispatch_async(_imagenes, ^{ [video cancelar]; });
    [_medir invalidate];
    [self soltarPantalla:YES];
    [_barra close];
    _barra = nil;
    [self pararSistema:NO];
    [_micro detener:NO alTerminar:nil];
    _micro = nil;
    _carpeta = nil;
}

- (BOOL)orden:(NSDictionary *)d {
    NSString *tipo = cadena(d[@"tipo"]);
    if ([tipo isEqual:@"estado"]) {
        if ([d[@"integrada"] isKindOfClass:NSNumber.class]) _integrada = [d[@"integrada"] boolValue];
        if ([d[@"oscuro"] isKindOfClass:NSNumber.class] && _oscuro != [d[@"oscuro"] boolValue]) {
            _oscuro = !_oscuro;
            [self aplicarTema];
        }
        if (d[@"micro"] && !_pausa && !_sinMicro && !_falloMicro) {
            NSString *micro = cadena(d[@"micro"]);
            if (micro.length && (_listoMicro || ![micro isEqual:@"Listening"])) _estadoMicro.stringValue = micro;
        }
        if (d[@"agente"]) _agente.stringValue = cadena(d[@"agente"]);
        _estadoMicro.toolTip = _estadoMicro.stringValue;
        _agente.toolTip = _agente.stringValue;
        if (!_dictado && d[@"respuesta"]) mostrarTexto(_respuesta, cadena(d[@"respuesta"]), YES);
        if ([d[@"notas"] isKindOfClass:NSNumber.class]) {
            NSInteger n = [d[@"notas"] integerValue];
            NSInteger fotos = [d[@"fotos"] isKindOfClass:NSNumber.class] ? [d[@"fotos"] integerValue] : 0;
            NSString *cuenta = [NSString stringWithFormat:@"%ld %@", (long)n, n == 1 ? @"note" : @"notes"];
            _notas.stringValue = fotos ? [cuenta stringByAppendingFormat:@" · %ld %@", (long)fotos, fotos == 1 ? @"image" : @"images"] : cuenta;
            _notas.toolTip = _notas.stringValue;
            _notas.hidden = _dictado || (!n && !fotos);
        }
        if ([d[@"control"] isKindOfClass:NSNumber.class]) {
            _control = !_dictado && [d[@"control"] boolValue];
            if (!_control && [_confirmacion hasPrefix:@"ff-"]) _confirmacion = nil;
        }
        [self actualizar];
    } else if ([tipo isEqual:@"confirmar"]) {
        NSString *texto = cadena(d[@"texto"]), *pedido = cadena(d[@"pedido"]);
        if (!texto.length) _confirmacion = nil;
        else {
            if (_dictado || _terminando || _pausa || pedido.length > 512 || ([pedido hasPrefix:@"ff-"] && (!_comparte || !_fuente.ventana)))
                return [self error:@"Cannot confirm this action now."];
            _confirmacion = pedido;
            mostrarTexto(_pregunta, texto, NO);
        }
        [self actualizar];
    } else if ([tipo isEqual:@"foto"]) {
        NSString *pedido = cadena(d[@"pedido"]);
        if (!pedido.length || pedido.length > 512 || (![pedido hasPrefix:@"ff-"] && ![d[@"ms"] isKindOfClass:NSNumber.class]))
            return [self error:@"Invalid screenshot request."];
        [self pedirFoto:pedido ms:[d[@"ms"] isKindOfClass:NSNumber.class] ? [d[@"ms"] longLongValue] : 0];
    } else if ([tipo isEqual:@"pausa"] && [d[@"si"] isKindOfClass:NSNumber.class]) {
        [self pausa:[d[@"si"] boolValue]];
    } else if ([tipo isEqual:@"terminar"]) {
        [self terminar:nil];
        return _terminando;
    } else return [self error:@"Unknown voice command."];
    return YES;
}
@end

static T4Voz *actual;

static int32_t rechazar(NSString *texto) {
    if (actual) [actual error:texto];
    else encolar(@"", 0, @{@"tipo":@"error", @"texto":texto});
    return 0;
}

int32_t t4_mac_voz_orden(const uint8_t *json, uint64_t n) {
    @autoreleasepool {
        if (!json || !n || n > 1024 * 1024) return rechazar(@"Invalid voice command length.");
        NSData *datos = [NSData dataWithBytesNoCopy:(void *)json length:n freeWhenDone:NO];
        NSDictionary *d = [NSJSONSerialization JSONObjectWithData:datos options:0 error:NULL];
        if (![d isKindOfClass:NSDictionary.class]) return rechazar(@"Invalid voice command.");
        NSString *tipo = cadena(d[@"tipo"]);
        if ([tipo isEqual:@"cerrar"]) {
            [actual cerrar];
            actual = nil;
            [novedades removeAllObjects];
            return 1;
        }
        if ([tipo isEqual:@"abrir"]) {
            NSString *sesion = cadena(d[@"sesion"]);
            if (actual) return rechazar(@"A voice session is already open.");
            [novedades removeAllObjects];
            if (!sesion.length || sesion.length > 128 || [sesion rangeOfString:@"[^A-Za-z0-9-]" options:NSRegularExpressionSearch].location != NSNotFound ||
                (d[@"dictado"] && ![d[@"dictado"] isKindOfClass:NSNumber.class]) ||
                (d[@"sinMicro"] && ![d[@"sinMicro"] isKindOfClass:NSNumber.class])) {
                encolar(sesion.length <= 128 ? sesion : @"", 0, @{@"tipo":@"fatal", @"texto":@"Invalid voice session."});
                return 0;
            }
            actual = [[T4Voz alloc] initConOrden:d];
            if (!actual) {
                encolar(sesion, 0, @{@"tipo":@"fatal", @"texto":@"Cannot open the private voice folder."});
                return 0;
            }
            [actual abrir];
            return 1;
        }
        if (!actual) return rechazar(@"No voice session is open.");
        return [actual orden:d];
    }
}

uint64_t t4_mac_voz_evento(uint8_t *out, uint64_t cap) {
    @autoreleasepool {
        NSData *datos = novedades.firstObject;
        if (!out || !datos || datos.length > cap) return 0;
        [datos getBytes:out length:datos.length];
        [novedades removeObjectAtIndex:0];
        return datos.length;
    }
}
