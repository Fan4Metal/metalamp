//! The external input ("line in"): a recording device read as a source
//! that never ends, so what another program plays into a virtual cable
//! (VB-Audio's "CABLE Input", chosen for that program in Windows' sound
//! settings) is heard through the processing and the visualizations, as
//! Winamp played its `line://` (the LineIn plugin). A shared WASAPI stream
//! read without events: the audio thread takes what has come at each of
//! its turns (10 ms), the device keeping up to `BUFFER` meanwhile.
//!
//! The cable's clock is not the sound card's: the engine keeps the delay
//! from one to the other even by playing a little faster or slower
//! (`Player::follow_live`), not by dropping or repeating samples.

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    DEVICE_STATE_ACTIVE, EDataFlow, IAudioCaptureClient, IAudioClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEXTENSIBLE, eCapture, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{HSTRING, Result};

use super::output::{Device, device_id, float_format};

/// The device's buffer, in 100 ns: what it keeps while the audio thread
/// does not read (its turns come every 10 ms; a pause leaves it to fill
/// and drop what is older).
const BUFFER: i64 = 2_000_000;

pub struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    pub rate: u32,
    pub channels: u16,
    /// The endpoint's id.
    pub id: String,
    /// Frames read since it was opened.
    pub frames: u64,
}

// The audio thread owns it; COM objects of the MTA may be used from it.
unsafe impl Send for Capture {}

impl Capture {
    /// The recording device `id`, started: its own rate and channel
    /// count, as 32-bit float.
    pub fn open(id: &str) -> Result<Capture> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let device = unsafe { enumerator.GetDevice(&HSTRING::from(id))? };
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
        // The device's own format when it is float, as Windows mixes in
        // shared mode; else that rate and channel count converted to it.
        let (rate, channels) = unsafe {
            let mix = client.GetMixFormat()?;
            let format = ((*mix).nSamplesPerSec, (*mix).nChannels);
            let wanted = float_format(format.0, format.1);
            let float = (*mix).wBitsPerSample == 32
                && ((*mix).wFormatTag == 3
                    || (*mix).wFormatTag == wanted.Format.wFormatTag
                        && {
                            let sub = std::ptr::read_unaligned(
                                std::ptr::addr_of!((*mix.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat),
                            );
                            let want = wanted.SubFormat;
                            sub == want
                        });
            let result = if float {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER, 0, mix, None)
            } else {
                let flags =
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &wanted.Format, None)
            };
            CoTaskMemFree(Some(mix as *const _));
            result?;
            format
        };
        let capture: IAudioCaptureClient = unsafe { client.GetService()? };
        unsafe { client.Start()? };
        log::debug!("line in: {id}, {rate} Hz, {channels} ch");
        Ok(Capture {
            client,
            capture,
            rate,
            channels,
            id: id.to_owned(),
            frames: 0,
        })
    }

    /// What has come since the last read, appended to `out` (none while
    /// nothing has: the device gives its packets every 10 ms or so).
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<()> {
        let channels = usize::from(self.channels.max(1));
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = frames as usize * channels;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.resize(out.len() + n, 0.0);
                } else {
                    out.extend_from_slice(std::slice::from_raw_parts(data.cast::<f32>(), n));
                }
                if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0
                    && self.frames > 0
                {
                    log::debug!("line in: samples lost (not read in time)");
                }
                self.capture.ReleaseBuffer(frames)?;
                self.frames += u64::from(frames);
            }
        }
        Ok(())
    }

    /// What has come and not been read, dropped: after a pause, so what
    /// is heard is what plays now.
    pub fn flush(&mut self) {
        let mut drop = Vec::new();
        if let Err(e) = self.read(&mut drop) {
            log::debug!("line in: {}", super::mf::describe(&e));
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// The active recording devices, on a thread of their own with COM (as
/// `output::list_devices`); empty when they cannot be listed.
pub fn list_inputs() -> Vec<Device> {
    std::thread::spawn(|| {
        let _com = super::mf::com_init_mta();
        endpoints(eCapture).unwrap_or_else(|e| {
            log::warn!("cannot list the recording devices: {}", super::mf::describe(&e));
            Vec::new()
        })
    })
    .join()
    .unwrap_or_default()
}

fn endpoints(flow: EDataFlow) -> Result<Vec<Device>> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let collection = unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)? };
    let count = unsafe { collection.GetCount()? };
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let Ok(device) = (unsafe { collection.Item(i) }) else {
            continue;
        };
        let id = device_id(&device);
        if id.is_empty() {
            continue;
        }
        let name = friendly_name(&device);
        let name = if name.is_empty() { id.clone() } else { name };
        out.push(Device { id, name });
    }
    Ok(out)
}

/// A device's property as text, empty when it has none.
fn property(
    device: &IMMDevice,
    key: &windows::Win32::Foundation::PROPERTYKEY,
) -> String {
    unsafe { device.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(key)) }
        .map(|v| v.to_string())
        .unwrap_or_default()
}

fn friendly_name(device: &IMMDevice) -> String {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    property(device, &PKEY_Device_FriendlyName)
}

/// The container of the devices that are no hardware (the virtual
/// cables, Steam's streaming devices): Windows puts all of them in this
/// one.
const NO_HARDWARE: &str = "{00000000-0000-0000-FFFF-FFFFFFFFFFFF}";

/// Whether what plays on the output `output` comes back on the input
/// `input` (both endpoint ids): the two ends of one virtual cable, a
/// device without hardware whose output and input are one adapter
/// ("VB-Audio Virtual Cable": "CABLE Input" plays into "CABLE Output").
/// A sound card's own line in and speakers are one adapter too, but in
/// a hardware container: no loop. Unknown (a device not found): no.
pub fn loops_back(input: &str, output: &str) -> bool {
    use windows::Win32::Devices::FunctionDiscovery::{
        PKEY_Device_ContainerId, PKEY_DeviceInterface_FriendlyName,
    };
    let Ok(enumerator) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }) else {
        return false;
    };
    let get = |id: &str| unsafe { enumerator.GetDevice(&HSTRING::from(id)) }.ok();
    let (Some(input), Some(output)) = (get(input), get(output)) else {
        return false;
    };
    let adapter = property(&input, &PKEY_DeviceInterface_FriendlyName);
    let virtual_device =
        |d: &IMMDevice| property(d, &PKEY_Device_ContainerId).eq_ignore_ascii_case(NO_HARDWARE);
    !adapter.is_empty()
        && adapter == property(&output, &PKEY_DeviceInterface_FriendlyName)
        && virtual_device(&input)
        && virtual_device(&output)
}

/// The ids of the active outputs, each with whether it plays into the
/// input `input` (`loops_back`: a virtual cable's other end). COM must be
/// up on this thread.
pub fn outputs_into(input: &str) -> Vec<(String, bool)> {
    endpoints(eRender)
        .unwrap_or_default()
        .into_iter()
        .map(|o| {
            let into = loops_back(input, &o.id);
            (o.id, into)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test line_in_devices -- --ignored --nocapture`: the
    /// recording devices, and which output loops back into each (VB-Audio's
    /// cable: CABLE Input into CABLE Output).
    #[test]
    #[ignore]
    fn line_in_devices() {
        let _com = super::super::mf::com_init_mta();
        let outputs = endpoints(eRender).unwrap();
        for input in endpoints(eCapture).unwrap() {
            let loops: Vec<&str> = outputs
                .iter()
                .filter(|o| loops_back(&input.id, &o.id))
                .map(|o| o.name.as_str())
                .collect();
            println!("{}: loops back from {loops:?}", input.name);
        }
    }

    /// `cargo test line_in_clock -- --ignored --nocapture`: how far the
    /// clock of VB-Audio's CABLE Output is from the default output
    /// device's, silence played (`METALAMP_SECONDS`, 60 by default), each
    /// against the system's clock; then the output played 0.2 % faster
    /// (`set_speed`) for 10 s, which must show.
    #[test]
    #[ignore]
    fn line_in_clock() {
        use super::super::output::{Output, Wasapi};
        use std::time::{Duration, Instant};
        let _com = super::super::mf::com_init_mta();
        let input = endpoints(eCapture)
            .unwrap()
            .into_iter()
            .find(|d| d.name.contains("CABLE Output"))
            .expect("VB-Audio's CABLE Output");
        let mut capture = Capture::open(&input.id).unwrap();
        let rate = capture.rate;
        let mut out = Wasapi::open(rate, capture.channels, "", true).expect("an adjustable output");
        let channels = usize::from(capture.channels);
        let seconds: u64 = std::env::var("METALAMP_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60);
        // The frames read from the cable, taken from the stream by the
        // output (written, less what it holds more than at the start) and
        // told by its clock, each a second.
        let mut run = |out: &mut Wasapi, secs: u64| -> (f64, f64, f64) {
            let mut got = Vec::new();
            let held = |out: &mut Wasapi| (out.buffer_frames() - out.room().unwrap()) as i64;
            // Settled first: the first packets come in a burst.
            capture.flush();
            let (began, heard0, read0, held0) =
                (Instant::now(), out.heard().unwrap(), capture.frames, held(out));
            let mut written = 0i64;
            while began.elapsed() < Duration::from_secs(secs) {
                std::thread::sleep(Duration::from_millis(10));
                got.clear();
                capture.read(&mut got).unwrap();
                let want = (rate as i64 / 10 - held(out)).max(0) as usize;
                out.write(&vec![0.0; want * channels]).unwrap();
                written += want as i64;
            }
            let t = began.elapsed().as_secs_f64();
            (
                (capture.frames - read0) as f64 / t,
                (written - (held(out) - held0)) as f64 / t,
                (out.heard().unwrap() - heard0) as f64 / t,
            )
        };
        out.write(&vec![0.0; rate as usize / 10 * channels]).unwrap();
        out.start().unwrap();
        // Over a second in: the clock's start aside.
        run(&mut out, 2);
        let (cable, card, clock) = run(&mut out, seconds);
        println!(
            "{} at {rate} Hz: the cable {cable:.2} Hz, the card took {card:.2} Hz (its clock {clock:.2}), the cable {:+.1} ppm",
            input.name,
            (cable / card - 1.0) * 1e6
        );
        assert!(out.set_speed(1.002).unwrap());
        let (_, faster, clock) = run(&mut out, 20);
        println!(
            "0.2 % faster: the card took {faster:.2} Hz (its clock {clock:.2}), {:+.0} ppm",
            (faster / card - 1.0) * 1e6
        );
        assert!((faster / card - 1.002).abs() < 0.0005);
    }
}
