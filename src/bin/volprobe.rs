// probe: figure out which COM path yields a working IAudioEndpointVolume
#[path = "../config.rs"]
mod config;
#[path = "../metrics.rs"]
mod metrics;

use windows::core::Interface;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};

fn main() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let en: IMMDeviceEnumerator = match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            Ok(e) => e,
            Err(e) => { println!("enumerator FAIL: {e}"); return; }
        };
        let dev = match en.GetDefaultAudioEndpoint(eRender, eConsole) {
            Ok(d) => d,
            Err(e) => { println!("endpoint device FAIL: {e}"); return; }
        };

        match dev.cast::<IAudioEndpointVolume>() {
            Ok(ep) => println!("cast() -> OK, vol={:?}", ep.GetMasterVolumeLevelScalar()),
            Err(e) => println!("cast() FAIL: {e}"),
        }

        match dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
            Ok(ep) => {
                println!("Activate<T>() -> OK");
                println!("  scalar = {:?}", ep.GetMasterVolumeLevelScalar());
                println!("  mute   = {:?}", ep.GetMute().map(|b| b.as_bool()));
            }
            Err(e) => println!("Activate<T>() FAIL: {e}"),
        }

        let cfg = config::BarConfig::default();
        let m = metrics::Metrics::new();
        let mut m2 = m;
        m2.refresh(&cfg);
        println!("Metrics.volume_pct = {:.1}", m2.volume_pct);
    }
}
