//! Draws a solid red NV12 frame through the video surface path and checks the pixels that come out.
//! On Windows it also uploads a frame no texture can hold, and checks that it costs only that tile:
//! the window still draws, the red tile is still there, and `VideoUploader::failed()` is true.
//!
//! Then 200 frames of 720p arrive while nothing draws, as they do for a window closed to the tray
//! or on a hidden workspace: the process may grow by one parked frame, not by a GPU staging buffer
//! per frame (`PARKED_GROWTH_LIMIT_MB`), and the next draw shows the last of them.
//!
//!   rig-surface-smoke
//!
//! Prints one line, `SURFACE_SMOKE result=... renderer="..." software=... parked_growth=...`, and exits:
//! 0 when the pixels are right, 3 when there's no surface path to test (no window, no device, or no
//! uploader), and 1 when the path ran and drew wrongly. A pass with `software=true` ran on a
//! software rasterizer (WARP on Windows, lavapipe on Linux): it proves the code, not a GPU. GPUI
//! only reads DXGI's software flag, which WARP ("Microsoft Basic Render Driver") doesn't set, so on
//! Windows the rig also looks the adapter up and calls it software by its vendor and device id.
//!
//! Linux renders headless, as rig-shot does. Windows has no headless renderer, so it opens a real
//! window.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use image::RgbaImage;

const WIDTH: f32 = 160.0;
const HEIGHT: f32 = 120.0;
const FRAME: u32 = 64;
/// BT.601 limited range red: what the patch reads every frame as.
const RED_YUV: (u8, u8, u8) = (81, 90, 240);
const TOLERANCE: i32 = 24;

/// BT.601 limited range green: the last of the frames that arrive while nothing draws.
const GREEN_YUV: (u8, u8, u8) = (145, 54, 34);
/// The parked-frame check: 720p frames, as a camera or a share sends, uploaded with no draw.
const PARKED_SIZE: (u32, u32) = (1280, 720);
const PARKED_FRAMES: usize = 200;
/// 200 frames written straight to the GPU keep 264 MB of staging until the next draw; one parked
/// frame is 1.4 MB.
const PARKED_GROWTH_LIMIT_MB: u64 = 64;

const NO_PATH: i32 = 3;
/// WARP, Direct3D's software rasterizer: "Microsoft Basic Render Driver".
#[cfg(any(target_os = "windows", test))]
const WARP_VENDOR_ID: u32 = 0x1414;
#[cfg(any(target_os = "windows", test))]
const WARP_DEVICE_ID: u32 = 0x8c;

/// Whether a DXGI adapter is a software rasterizer: the flag, or WARP by its ids.
#[cfg(any(target_os = "windows", test))]
fn is_software_adapter(vendor_id: u32, device_id: u32, software_flag: bool) -> bool {
    software_flag || (vendor_id == WARP_VENDOR_ID && device_id == WARP_DEVICE_ID)
}

/// The DXGI adapter GPUI named `device_name`: its "vendor:device" ids and whether it's software.
#[cfg(target_os = "windows")]
fn dxgi_adapter(device_name: &str) -> Option<(String, bool)> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
    };
    // SAFETY: plain DXGI calls on a factory we own; the descriptions are copied out.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    (0..)
        .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
        .filter_map(|adapter| unsafe { adapter.GetDesc1() }.ok())
        .find(|desc| String::from_utf16_lossy(&desc.Description).trim_matches('\0') == device_name)
        .map(|desc| {
            let flag = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
            (
                format!("{:#x}:{:#x}", desc.VendorId, desc.DeviceId),
                is_software_adapter(desc.VendorId, desc.DeviceId, flag),
            )
        })
}

#[cfg(not(target_os = "windows"))]
fn dxgi_adapter(_: &str) -> Option<(String, bool)> {
    None
}

struct Smoke {
    red: VideoSurfaceId,
    broken: VideoSurfaceId,
}

impl Render for Smoke {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (red, broken) = (self.red, self.broken);
        div().size_full().bg(white()).child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    // The red tile in the middle half; the broken one in the top-left corner.
                    let quarter = size(bounds.size.width / 4.0, bounds.size.height / 4.0);
                    let middle = Bounds {
                        origin: bounds.origin + point(quarter.width, quarter.height),
                        size: size(bounds.size.width / 2.0, bounds.size.height / 2.0),
                    };
                    window.paint_video_surface(middle, Corners::default(), red);
                    let corner = Bounds {
                        origin: bounds.origin,
                        size: size(quarter.width / 2.0, quarter.height / 2.0),
                    };
                    window.paint_video_surface(corner, Corners::default(), broken);
                },
            )
            .size_full(),
        )
    }
}

/// What a run found, before it's printed.
struct Outcome {
    renderer: String,
    software: Option<bool>,
    /// "vendor:device" of the DXGI adapter, on Windows when it was found.
    adapter: Option<String>,
    isolation: &'static str,
    /// How much the process grew while frames came in and nothing drew; `None` where the rig
    /// can't read its own memory.
    parked_growth_mb: Option<u64>,
}

enum Failure {
    NoPath(String),
    Wrong(String),
}

fn red_frame(y: &mut Vec<u8>, uv: &mut Vec<u8>) {
    *y = vec![RED_YUV.0; (FRAME * FRAME) as usize];
    *uv = [RED_YUV.1, RED_YUV.2].repeat((FRAME * FRAME / 4) as usize);
}

fn solid_frame(colour: (u8, u8, u8), (width, height): (u32, u32)) -> (Vec<u8>, Vec<u8>) {
    let y = vec![colour.0; (width * height) as usize];
    let uv = [colour.1, colour.2].repeat((width.div_ceil(2) * height.div_ceil(2)) as usize);
    (y, uv)
}

/// The process's resident memory (Linux) or private bytes (Windows), in MB.
#[cfg(target_os = "linux")]
fn process_memory_mb() -> Option<u64> {
    let rollup = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let kb: u64 = rollup
        .lines()
        .find_map(|line| line.strip_prefix("Rss:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    Some(kb / 1024)
}

#[cfg(target_os = "windows")]
fn process_memory_mb() -> Option<u64> {
    use windows::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: the pseudo-handle needs no closing, and the struct is ours, with its size given.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
    };
    ok.as_bool()
        .then(|| counters.PrivateUsage as u64 / (1024 * 1024))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn process_memory_mb() -> Option<u64> {
    None
}

fn near(pixel: [u8; 4], want: [u8; 3]) -> bool {
    (0..3).all(|i| (i32::from(pixel[i]) - i32::from(want[i])).abs() <= TOLERANCE)
}

fn check_red(image: &RgbaImage, when: &str) -> std::result::Result<(), Failure> {
    check_tile(image, [255, 0, 0], "red", when)
}

fn check_tile(
    image: &RgbaImage,
    want: [u8; 3],
    name: &str,
    when: &str,
) -> std::result::Result<(), Failure> {
    let (w, h) = image.dimensions();
    let centre = image.get_pixel(w / 2, h / 2).0;
    if !near(centre, want) {
        return Err(Failure::Wrong(format!(
            "{when}: the tile's centre is {centre:?}, not {name}"
        )));
    }
    // Outside every tile: the background, so the tile kept to its bounds.
    let outside = image.get_pixel(w - 2, h - 2).0;
    if !near(outside, [255, 255, 255]) {
        return Err(Failure::Wrong(format!(
            "{when}: the background is {outside:?}, not white"
        )));
    }
    Ok(())
}

/// Frames that come in while the window doesn't draw (closed to the tray, on a hidden workspace)
/// must cost one parked frame, not one GPU staging buffer each until the next draw, and the draw
/// that follows must show the last of them. Returns how much the process grew, where it can tell.
fn parked_frames(
    surface: VideoSurfaceId,
    uploader: &dyn VideoUploader,
    window: &mut Window,
    cx: &mut App,
) -> std::result::Result<Option<u64>, Failure> {
    let wrong = |error: anyhow::Error| Failure::Wrong(format!("{error:#}"));
    let (width, height) = PARKED_SIZE;
    let red = solid_frame(RED_YUV, PARKED_SIZE);
    let green = solid_frame(GREEN_YUV, PARKED_SIZE);
    let upload = |planes: &(Vec<u8>, Vec<u8>)| {
        uploader.upload(
            surface,
            &Nv12Frame {
                width,
                height,
                y: &planes.0,
                y_stride: width,
                uv: &planes.1,
                uv_stride: width.div_ceil(2) * 2,
            },
        );
    };
    // Warm up at this size (textures, the first draw's buffers), then measure from there.
    upload(&red);
    window.render_frame(cx);
    window.render_to_image().map_err(wrong)?;
    let before = process_memory_mb();
    for _ in 1..PARKED_FRAMES {
        upload(&red);
    }
    upload(&green);
    let growth = before
        .zip(process_memory_mb())
        .map(|(before, after)| after.saturating_sub(before));
    if let Some(growth) = growth
        && growth > PARKED_GROWTH_LIMIT_MB
    {
        return Err(Failure::Wrong(format!(
            "{PARKED_FRAMES} frames of {width}x{height} with no draw grew the process by {growth} MB \
             (limit {PARKED_GROWTH_LIMIT_MB} MB): frames are kept until a draw, not parked"
        )));
    }
    window.render_frame(cx);
    let image = window.render_to_image().map_err(wrong)?;
    check_tile(
        &image,
        [0, 255, 0],
        "green",
        "the draw after frames that came in while nothing drew",
    )?;
    Ok(growth)
}

fn smoke(
    handle: AnyWindowHandle,
    smoke: &Smoke,
    cx: &mut App,
) -> std::result::Result<Outcome, Failure> {
    let wrong = |error: anyhow::Error| Failure::Wrong(format!("{error:#}"));
    cx.update_window(handle, |_, window, cx| {
        let specs = window.gpu_specs();
        let renderer = specs
            .as_ref()
            .map(|specs| format!("{} ({})", specs.device_name, specs.driver_name))
            .unwrap_or_else(|| "unknown".to_owned());
        let adapter = specs
            .as_ref()
            .and_then(|specs| dxgi_adapter(&specs.device_name));
        let software = specs.map(|specs| {
            specs.is_software_emulated || adapter.as_ref().is_some_and(|(_, software)| *software)
        });
        let adapter = adapter.map(|(ids, _)| ids);
        let Some(uploader) = window.video_uploader() else {
            return Err(Failure::NoPath("the renderer has no video uploader".into()));
        };
        let (mut y, mut uv) = (Vec::new(), Vec::new());
        red_frame(&mut y, &mut uv);
        uploader.upload(
            smoke.red,
            &Nv12Frame {
                width: FRAME,
                height: FRAME,
                y: &y,
                y_stride: FRAME,
                uv: &uv,
                uv_stride: FRAME,
            },
        );
        window.render_frame(cx);
        let image = window.render_to_image().map_err(wrong)?;
        check_red(&image, "a good frame")?;
        if uploader.failed() {
            return Err(Failure::Wrong("a good frame set failed()".into()));
        }

        let isolation = if cfg!(target_os = "windows") {
            // No texture is 0x0, so writing this one fails.
            uploader.upload(
                smoke.broken,
                &Nv12Frame {
                    width: 0,
                    height: 0,
                    y: &[],
                    y_stride: 0,
                    uv: &[],
                    uv_stride: 0,
                },
            );
            window.render_frame(cx);
            let image = window.render_to_image().map_err(wrong)?;
            check_red(&image, "after a broken frame")?;
            if !uploader.failed() {
                return Err(Failure::Wrong("a broken frame didn't set failed()".into()));
            }
            "ok"
        } else {
            "skipped"
        };
        let parked_growth_mb = parked_frames(smoke.red, uploader.as_ref(), window, cx)?;
        Ok(Outcome {
            renderer,
            software,
            adapter,
            isolation,
            parked_growth_mb,
        })
    })
    .map_err(|error| Failure::Wrong(format!("{error:#}")))?
}

fn options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WIDTH), px(HEIGHT)),
        })),
        focus: false,
        show: cfg!(target_os = "windows"),
        ..Default::default()
    }
}

fn open(cx: &mut App) -> std::result::Result<(AnyWindowHandle, Smoke), Failure> {
    let ids = Smoke {
        red: VideoSurfaceId::next(),
        broken: VideoSurfaceId::next(),
    };
    let view = Smoke {
        red: ids.red,
        broken: ids.broken,
    };
    let handle = cx
        .open_window(options(), |_, cx| cx.new(|_| view))
        .map_err(|error| Failure::NoPath(format!("couldn't open a window: {error:#}")))?;
    Ok((handle.into(), ids))
}

fn run(cx: &mut App) -> std::result::Result<Outcome, Failure> {
    let (handle, ids) = open(cx)?;
    smoke(handle, &ids, cx)
}

fn report(result: std::result::Result<Outcome, Failure>) -> i32 {
    match result {
        Ok(outcome) => {
            let software = match outcome.software {
                Some(software) => software.to_string(),
                None => "unknown".to_owned(),
            };
            let adapter = outcome
                .adapter
                .map(|ids| format!(" adapter={ids}"))
                .unwrap_or_default();
            let parked = outcome
                .parked_growth_mb
                .map_or_else(|| "unmeasured".to_owned(), |mb| format!("{mb}MB"));
            println!(
                "SURFACE_SMOKE result=pass renderer=\"{}\" software={software}{adapter} isolation={} parked_growth={parked}",
                outcome.renderer, outcome.isolation
            );
            0
        }
        Err(Failure::NoPath(why)) => {
            println!("SURFACE_SMOKE result=not-tested reason=\"{why}\"");
            NO_PATH
        }
        Err(Failure::Wrong(why)) => {
            println!("SURFACE_SMOKE result=fail reason=\"{why}\"");
            1
        }
    }
}

#[cfg(target_os = "windows")]
fn main() {
    gpui_kit::application().run(|cx| {
        let code = report(run(cx));
        std::process::exit(code);
    });
}

#[cfg(not(target_os = "windows"))]
fn main() {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        std::sync::Arc::new(()),
        gpui_kit::platform::current_headless_renderer,
    );
    let code = cx.update(|cx| report(run(cx)));
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's glob brings its own `test` attribute.
    use super::is_software_adapter;

    #[test]
    fn warp_is_software_by_its_ids() {
        assert!(is_software_adapter(0x1414, 0x8c, false));
    }

    #[test]
    fn the_dxgi_software_flag_is_software() {
        assert!(is_software_adapter(0x10de, 0x2684, true));
    }

    #[test]
    fn hardware_and_other_microsoft_adapters_are_not() {
        assert!(!is_software_adapter(0x10de, 0x2684, false));
        assert!(!is_software_adapter(0x8086, 0x8c, false));
        // Hyper-V's display adapter: Microsoft's vendor id, not WARP's device id.
        assert!(!is_software_adapter(0x1414, 0x5353, false));
    }
}
