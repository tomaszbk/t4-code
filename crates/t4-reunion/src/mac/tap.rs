//! Todo lo que suena en la Mac, sin tocar la salida: una derivación de Core Audio (macOS 14.2) leída
//! por un dispositivo privado que nadie más ve.
//!
//! De Hex (https://github.com/anomalyco/hex), MIT, Copyright (c) 2026 Christopher Langton:
//! `src/meeting/macos/tap.rs` y `src/meeting/macos.rs`.

use std::ffi::CStr;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_audio::{
    AudioDeviceCreateIOProcIDWithBlock, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID,
    AudioDeviceStart, AudioDeviceStop, AudioHardwareCreateAggregateDevice,
    AudioHardwareDestroyAggregateDevice, AudioObjectGetPropertyData, AudioObjectID,
    AudioObjectPropertyAddress, CATapDescription, CATapMuteBehavior,
    kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceNameKey,
    kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey,
    kAudioAggregateDeviceUIDKey, kAudioHardwarePropertyTranslatePIDToProcessObject,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey, kAudioTapPropertyFormat,
};
use objc2_core_audio_types::{
    AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, kAudioFormatFlagIsFloat,
    kAudioFormatFlagIsNonInterleaved,
};
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

use super::ring::{SampleConsumer, sample_ring};

type Create = unsafe extern "C-unwind" fn(*const CATapDescription, *mut AudioObjectID) -> i32;
type Destroy = unsafe extern "C-unwind" fn(AudioObjectID) -> i32;

/// Buscadas al usarlas: enlazadas, T4 no abriría en un macOS anterior.
fn tap_functions() -> Option<(Create, Destroy)> {
    // SAFETY: Both symbols are checked and have these signatures in CoreAudio's headers.
    unsafe {
        let find = |name: &CStr| libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        let create = find(c"AudioHardwareCreateProcessTap");
        let destroy = find(c"AudioHardwareDestroyProcessTap");
        if create.is_null() || destroy.is_null() {
            return None;
        }
        Some((
            std::mem::transmute::<*mut libc::c_void, Create>(create),
            std::mem::transmute::<*mut libc::c_void, Destroy>(destroy),
        ))
    }
}

/// Se desarma al soltarla.
pub(super) struct Tap {
    tap: AudioObjectID,
    aggregate: AudioObjectID,
    io_proc: AudioDeviceIOProcID,
}

fn check(status: i32, context: &str) -> Result<(), String> {
    match status {
        0 => Ok(()),
        _ => Err(format!("{context} (OSStatus {status})")),
    }
}

impl Tap {
    /// `vueltas` cuenta los ciclos de Core Audio: si deja de crecer, se cortó.
    pub(super) fn start(vueltas: Arc<AtomicU64>) -> Result<(Self, u32, SampleConsumer), String> {
        let (create, _) = tap_functions().ok_or("Meetings need macOS 14.2 or later")?;
        let description = tap_description();
        let mut tap = Self {
            tap: 0,
            aggregate: 0,
            io_proc: None,
        };
        // SAFETY: `description` is a valid tap description; `tap.tap` is writable.
        check(
            unsafe { create(Retained::as_ptr(&description), &mut tap.tap) },
            "could not listen to the system audio",
        )?;
        let format = tap_format(tap.tap)?;
        if format.mFormatFlags & kAudioFormatFlagIsFloat == 0 || format.mBitsPerChannel != 32 {
            return Err("unsupported system audio format".into());
        }
        let rate = format.mSampleRate.round() as u32;
        // SAFETY: Reading the UUID of a live description.
        let tap_uid = unsafe { description.UUID() }.UUIDString();
        tap.aggregate = create_aggregate(&tap_uid)?;

        let (producer, consumer) = sample_ring(rate);
        let channels = format.mChannelsPerFrame.max(1) as usize;
        let non_interleaved = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0;
        let block = RcBlock::new(
            move |_now: NonNull<AudioTimeStamp>,
                  input: NonNull<AudioBufferList>,
                  _input_time: NonNull<AudioTimeStamp>,
                  _output: NonNull<AudioBufferList>,
                  _output_time: NonNull<AudioTimeStamp>| {
                vueltas.fetch_add(1, Ordering::Relaxed);
                // SAFETY: Core Audio passes a valid buffer list for this cycle.
                unsafe { producer.push_audio_buffer_list(input, channels, non_interleaved) };
            },
        );
        let mut io_proc: AudioDeviceIOProcID = None;
        // SAFETY: The aggregate exists; Core Audio copies the block.
        check(
            unsafe {
                AudioDeviceCreateIOProcIDWithBlock(
                    NonNull::from(&mut io_proc),
                    tap.aggregate,
                    None,
                    RcBlock::as_ptr(&block),
                )
            },
            "could not read the system audio",
        )?;
        tap.io_proc = io_proc;
        // SAFETY: Starting the IOProc created above.
        check(
            unsafe { AudioDeviceStart(tap.aggregate, tap.io_proc) },
            "could not start the system audio",
        )?;
        Ok((tap, rate, consumer))
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: Each identifier was created by this tap and is torn down once, in reverse order.
        unsafe {
            if self.aggregate != 0 {
                if self.io_proc.is_some() {
                    AudioDeviceStop(self.aggregate, self.io_proc);
                    AudioDeviceDestroyIOProcID(self.aggregate, self.io_proc);
                }
                AudioHardwareDestroyAggregateDevice(self.aggregate);
            }
            if self.tap != 0
                && let Some((_, destroy)) = tap_functions()
            {
                destroy(self.tap);
            }
        }
    }
}

/// Todo menos lo que suene desde T4.
fn tap_description() -> Retained<CATapDescription> {
    let own: Vec<_> = own_process_object()
        .map(NSNumber::new_u32)
        .into_iter()
        .collect();
    let own = NSArray::from_retained_slice(&own);
    // SAFETY: Standard CATapDescription initialization and setters.
    unsafe {
        let d =
            CATapDescription::initMonoGlobalTapButExcludeProcesses(CATapDescription::alloc(), &own);
        d.setName(&NSString::from_str("T4 meeting"));
        d.setPrivate(true);
        d.setMuteBehavior(CATapMuteBehavior::Unmuted);
        d
    }
}

fn object<T: objc2::Message>(value: Retained<T>) -> Retained<AnyObject> {
    // SAFETY: Every Objective-C object is an `AnyObject`.
    unsafe { Retained::cast_unchecked(value) }
}

fn create_aggregate(tap_uid: &NSString) -> Result<AudioObjectID, String> {
    fn key(name: &CStr) -> Retained<NSString> {
        NSString::from_str(name.to_str().unwrap_or_default())
    }
    // Una derivación rehecha no puede usar el nombre de la anterior.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let uid = format!(
        "local.t4.meeting.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let sub_tap: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_retained_objects(
        &[
            &*key(kAudioSubTapUIDKey),
            &*key(kAudioSubTapDriftCompensationKey),
        ],
        &[
            object(NSString::from_str(&tap_uid.to_string())),
            object(NSNumber::new_bool(true)),
        ],
    );
    let description: Retained<NSDictionary<NSString, AnyObject>> =
        NSDictionary::from_retained_objects(
            &[
                &*key(kAudioAggregateDeviceNameKey),
                &*key(kAudioAggregateDeviceUIDKey),
                &*key(kAudioAggregateDeviceIsPrivateKey),
                &*key(kAudioAggregateDeviceTapAutoStartKey),
                &*key(kAudioAggregateDeviceTapListKey),
            ],
            &[
                object(NSString::from_str("T4 meeting")),
                object(NSString::from_str(&uid)),
                object(NSNumber::new_bool(true)),
                object(NSNumber::new_bool(true)),
                object(NSArray::from_retained_slice(&[sub_tap])),
            ],
        );
    let mut aggregate: AudioObjectID = 0;
    // SAFETY: NSDictionary is toll-free bridged to CFDictionary.
    let dictionary: &CFDictionary =
        unsafe { &*(Retained::as_ptr(&description) as *const CFDictionary) };
    // SAFETY: Both arguments are live for the call.
    check(
        unsafe { AudioHardwareCreateAggregateDevice(dictionary, NonNull::from(&mut aggregate)) },
        "could not open the system audio",
    )?;
    Ok(aggregate)
}

fn address(selector: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    }
}

fn own_process_object() -> Option<AudioObjectID> {
    let pid = std::process::id() as i32;
    let mut object: AudioObjectID = 0;
    let mut size = size_of::<AudioObjectID>() as u32;
    let address = address(kAudioHardwarePropertyTranslatePIDToProcessObject);
    // SAFETY: The qualifier is a pid and the output is one AudioObjectID.
    let status = unsafe {
        AudioObjectGetPropertyData(
            kAudioObjectSystemObject as AudioObjectID,
            NonNull::from(&address),
            size_of::<i32>() as u32,
            (&raw const pid).cast(),
            NonNull::from(&mut size),
            NonNull::from(&mut object).cast(),
        )
    };
    (status == 0 && object != 0).then_some(object)
}

fn tap_format(tap: AudioObjectID) -> Result<AudioStreamBasicDescription, String> {
    let mut format = AudioStreamBasicDescription {
        mSampleRate: 0.0,
        mFormatID: 0,
        mFormatFlags: 0,
        mBytesPerPacket: 0,
        mFramesPerPacket: 0,
        mBytesPerFrame: 0,
        mChannelsPerFrame: 0,
        mBitsPerChannel: 0,
        mReserved: 0,
    };
    let mut size = size_of::<AudioStreamBasicDescription>() as u32;
    let address = address(kAudioTapPropertyFormat);
    // SAFETY: The output buffer is one AudioStreamBasicDescription.
    check(
        unsafe {
            AudioObjectGetPropertyData(
                tap,
                NonNull::from(&address),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut format).cast(),
            )
        },
        "could not read the system audio format",
    )?;
    match format.mSampleRate > 0.0 {
        true => Ok(format),
        false => Err("the system audio has no sample rate".into()),
    }
}
