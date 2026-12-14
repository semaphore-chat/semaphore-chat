//! The "Video encoder" setting: which H.264 encoder a screen share should try first.
//!
//! Automatic is the default and the fallback: NVENC, then VA-API, then the software encoder on
//! Linux; the Media Foundation MFTs on Windows, in DXGI order, then the software one. A chosen
//! encoder is a stable id, matched against the list [`options`] returns. Nothing here activates an
//! encoder: NVENC and VA-API answer from files until a share starts, and Media Foundation asks the
//! registry only. The pick reaches the factory as a backend tag on the sender (NVENC, VA-API,
//! software) plus, for a particular GPU or MFT, a process-wide preference: the VA-API render node
//! the probe tries first, or the MFT `Choices` puts first. A pick that fails falls back to
//! Automatic instead of failing the share.

use livekit::webrtc::rtp_sender::VideoEncoderBackend;

/// The automatic choice's id; also what a stored id that no longer matches means.
pub const AUTOMATIC_ID: &str = "auto";
/// One encoder this machine has, for the setting's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderOption {
    /// Stable across reboots where it can be (an MFT's CLSID and GPU, a backend and render node).
    pub id: String,
    /// A plain name that includes the GPU where known.
    pub label: String,
}

/// What the setting chose: Automatic, or the option with this id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    Automatic,
    Chosen { id: String, label: String },
}

/// The encoder a setting id names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Automatic,
    Nvenc,
    Vaapi(String),
    MediaFoundation {
        clsid: String,
        vendor_id: u32,
        adapter: String,
    },
    Software,
}

impl Kind {
    fn parse(id: &str) -> Option<Self> {
        match id {
            AUTOMATIC_ID => return Some(Self::Automatic),
            "nvenc" => return Some(Self::Nvenc),
            "software" => return Some(Self::Software),
            _ => {}
        }
        if let Some(device) = id.strip_prefix("vaapi:") {
            return Some(Self::Vaapi(device.to_owned()));
        }
        if let Some(rest) = id.strip_prefix("mf:") {
            // mf:<clsid>:<vendor id>:<adapter description>
            let mut parts = rest.splitn(3, ':');
            let clsid = parts.next()?.to_owned();
            let vendor_id = parts.next()?.parse().ok()?;
            let adapter = parts.next().unwrap_or_default().to_owned();
            if clsid.is_empty() {
                return None;
            }
            return Some(Self::MediaFoundation {
                clsid,
                vendor_id,
                adapter,
            });
        }
        None
    }

    fn backend(&self) -> VideoEncoderBackend {
        match self {
            Self::Automatic => VideoEncoderBackend::Auto,
            Self::Nvenc => VideoEncoderBackend::Nvenc,
            Self::Vaapi(_) => VideoEncoderBackend::Vaapi,
            Self::MediaFoundation { .. } => VideoEncoderBackend::Hardware,
            Self::Software => VideoEncoderBackend::Software,
        }
    }
}

/// The option `choice` names: an exact id match, else Automatic. A stored id for a GPU that is
/// gone reads as Automatic, so an unplugged card never breaks a share.
pub fn select(choice: Option<&str>, options: &[EncoderOption]) -> Selection {
    let Some(id) = choice.filter(|id| *id != AUTOMATIC_ID) else {
        return Selection::Automatic;
    };
    options
        .iter()
        .find(|option| option.id == id)
        .map(|option| Selection::Chosen {
            id: option.id.clone(),
            label: option.label.clone(),
        })
        .unwrap_or(Selection::Automatic)
}

/// The backend tag the sender carries. Automatic leaves the factory's own order alone.
pub fn backend(selection: &Selection) -> VideoEncoderBackend {
    match selection {
        Selection::Automatic => VideoEncoderBackend::Auto,
        Selection::Chosen { id, .. } => Kind::parse(id)
            .map(|kind| kind.backend())
            .unwrap_or(VideoEncoderBackend::Auto),
    }
}

/// Sets the process-wide preference the next share's factory and probe read. Automatic (and
/// every pick that needs no GPU detail) clears both, so an earlier share's preference never
/// lingers.
pub fn apply(selection: &Selection) {
    let kind = match selection {
        Selection::Automatic => Kind::Automatic,
        Selection::Chosen { id, .. } => Kind::parse(id).unwrap_or(Kind::Automatic),
    };
    #[cfg(target_os = "linux")]
    {
        use livekit::webrtc::native::vaapi;
        let device = match &kind {
            Kind::Vaapi(device) => device.as_str(),
            _ => "",
        };
        vaapi::set_preferred_device(device);
    }
    #[cfg(target_os = "windows")]
    {
        use livekit::webrtc::native::mediafoundation;
        match (&kind, selection) {
            (
                Kind::MediaFoundation {
                    clsid,
                    vendor_id,
                    adapter,
                },
                Selection::Chosen { label, .. },
            ) => {
                mediafoundation::set_preferred_encoder(label, clsid, *vendor_id, adapter);
            }
            _ => mediafoundation::clear_preferred_encoder(),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = kind;
    }
}

/// The backend a share starts with, and why a chosen encoder gave way to Automatic. Checked after
/// the share-start probe; a chosen encoder that cannot work never fails the share.
pub fn effective(selection: &Selection) -> (VideoEncoderBackend, Option<String>) {
    match unavailable_reason(selection) {
        Some(reason) => (VideoEncoderBackend::Auto, Some(reason)),
        None => (backend(selection), None),
    }
}

/// Why a chosen encoder cannot be used, after the share-start probe ran; `None` when it can.
/// For Automatic there is nothing to check: its order falls through on its own.
pub fn unavailable_reason(selection: &Selection) -> Option<String> {
    let Selection::Chosen { id, .. } = selection else {
        return None;
    };
    let kind = Kind::parse(id)?;
    match kind {
        Kind::Automatic => None,
        Kind::Nvenc => nvenc_problem(),
        Kind::Vaapi(device) => vaapi_problem(&device),
        Kind::MediaFoundation {
            clsid,
            vendor_id,
            adapter,
        } => mediafoundation_problem(&clsid, vendor_id, &adapter),
        Kind::Software => software_problem(),
    }
}

#[cfg(target_os = "linux")]
fn nvenc_problem() -> Option<String> {
    use livekit::webrtc::native::nvenc;
    if !nvenc::compiled_in() {
        return Some("NVENC is not built into this app".into());
    }
    let probe = nvenc::state();
    if probe.probed {
        return (!probe.available).then(|| one_line(&probe.report));
    }
    let guess = nvenc::likely();
    (!guess.likely).then(|| one_line(&guess.reason))
}

#[cfg(not(target_os = "linux"))]
fn nvenc_problem() -> Option<String> {
    Some("NVENC is not available on this system".into())
}

#[cfg(target_os = "linux")]
fn vaapi_problem(device: &str) -> Option<String> {
    use livekit::webrtc::native::vaapi;
    if !vaapi::compiled_in() {
        return Some("VA-API is not built into this app".into());
    }
    let probe = vaapi::state();
    if !probe.probed {
        return (!vaapi::likely().likely).then(|| one_line(&vaapi::likely().reason));
    }
    if !probe.available {
        return Some(one_line(&probe.report));
    }
    (probe.device != device).then(|| {
        format!(
            "the probe found an encoder on {} instead",
            if probe.device.is_empty() {
                "another render node"
            } else {
                &probe.device
            }
        )
    })
}

#[cfg(not(target_os = "linux"))]
fn vaapi_problem(_device: &str) -> Option<String> {
    Some("VA-API is not available on this system".into())
}

#[cfg(target_os = "windows")]
fn mediafoundation_problem(clsid: &str, vendor_id: u32, adapter: &str) -> Option<String> {
    use livekit::webrtc::native::mediafoundation;
    if !mediafoundation::compiled_in() {
        return Some("Media Foundation is not built into this app".into());
    }
    if !mediafoundation::available() {
        let state = mediafoundation::state();
        return Some(if state.report.is_empty() {
            "Media Foundation found no H.264 encoder".into()
        } else {
            one_line(&state.report)
        });
    }
    let id = mediafoundation_id(clsid, vendor_id, adapter);
    let present = mediafoundation::encoders().into_iter().any(|encoder| {
        mediafoundation_id(&encoder.clsid, encoder.vendor_id, &encoder.adapter) == id
    });
    (!present).then(|| "the encoder is no longer present".into())
}

#[cfg(not(target_os = "windows"))]
fn mediafoundation_problem(_clsid: &str, _vendor_id: u32, _adapter: &str) -> Option<String> {
    Some("Media Foundation is not available on this system".into())
}

fn software_problem() -> Option<String> {
    crate::openh264::loaded_version()
        .is_none()
        .then(|| "Cisco's OpenH264 is not loaded".into())
}

fn one_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.is_empty() {
        "no usable encoder".into()
    } else {
        line.to_owned()
    }
}

/// Every encoder this machine has, for the setting's list. Nothing is activated: NVENC and VA-API
/// answer from files until a share starts, Media Foundation from the registry.
pub fn options() -> Vec<EncoderOption> {
    let mut options = Vec::new();
    #[cfg(target_os = "linux")]
    linux_options(&mut options);
    #[cfg(target_os = "windows")]
    windows_options(&mut options);
    options
}

#[cfg(target_os = "linux")]
fn linux_options(options: &mut Vec<EncoderOption>) {
    use livekit::webrtc::native::{nvenc, vaapi};

    if nvenc::compiled_in() {
        let probe = nvenc::state();
        let available = if probe.probed {
            probe.available
        } else {
            nvenc::likely().likely
        };
        if available {
            let gpu = if probe.device.is_empty() {
                nvidia_gpu_name()
            } else {
                Some(probe.device.clone())
            };
            let label = match gpu {
                Some(gpu) => format!("{gpu} (NVENC)"),
                None => "NVIDIA (NVENC)".into(),
            };
            options.push(EncoderOption {
                id: "nvenc".into(),
                label,
            });
        }
    }

    if vaapi::compiled_in() {
        let probe = vaapi::state();
        if probe.probed && probe.available {
            options.push(EncoderOption {
                id: format!("vaapi:{}", probe.device),
                label: format!("{} (VA-API, {})", vaapi_vendor(&probe.vendor), probe.device),
            });
        } else if !probe.probed {
            for candidate in vaapi::candidates() {
                options.push(EncoderOption {
                    id: format!("vaapi:{}", candidate.device),
                    label: format!(
                        "{} (VA-API, {})",
                        vaapi_kernel_vendor(&candidate.kernel_driver),
                        candidate.device
                    ),
                });
            }
        }
    }

    if crate::openh264::loaded_version().is_some() {
        options.push(EncoderOption {
            id: "software".into(),
            label: "Software H.264 (OpenH264)".into(),
        });
    }
}

/// The GPU's name from NVIDIA's procfs, without initialising CUDA. None when it isn't there.
#[cfg(target_os = "linux")]
fn nvidia_gpu_name() -> Option<String> {
    let entries = std::fs::read_dir("/proc/driver/nvidia/gpus").ok()?;
    for entry in entries.flatten() {
        let information = std::fs::read_to_string(entry.path().join("information")).ok()?;
        for line in information.lines() {
            if let Some(model) = line.strip_prefix("Model:") {
                let model = model.trim();
                if !model.is_empty() {
                    return Some(model.to_owned());
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn vaapi_kernel_vendor(kernel_driver: &str) -> &'static str {
    match kernel_driver {
        "i915" | "xe" => "Intel",
        "amdgpu" | "radeon" => "AMD",
        _ => "GPU",
    }
}

/// The probe's vendor string ("Intel iHD driver ...") cut to the make, as the list says it.
#[cfg(target_os = "linux")]
fn vaapi_vendor(vendor: &str) -> &'static str {
    let lower = vendor.to_ascii_lowercase();
    if lower.contains("intel") {
        "Intel"
    } else if lower.contains("amd") || lower.contains("mesa") || lower.contains("radeon") {
        "AMD"
    } else {
        "GPU"
    }
}

#[cfg(target_os = "windows")]
fn windows_options(options: &mut Vec<EncoderOption>) {
    use livekit::webrtc::native::mediafoundation;
    if mediafoundation::compiled_in() && mediafoundation::exists() {
        for encoder in mediafoundation::encoders() {
            if encoder.hardware {
                let label = if encoder.adapter.is_empty() {
                    encoder.name.clone()
                } else {
                    format!(
                        "{} ({})",
                        encoder.adapter,
                        mediafoundation_kind(encoder.vendor_id)
                    )
                };
                options.push(EncoderOption {
                    id: mediafoundation_id(&encoder.clsid, encoder.vendor_id, &encoder.adapter),
                    label,
                });
            } else {
                options.push(EncoderOption {
                    id: mediafoundation_id(&encoder.clsid, 0, ""),
                    label: "Software H.264 (Windows)".into(),
                });
            }
        }
    }
    if crate::openh264::loaded_version().is_some() {
        options.push(EncoderOption {
            id: "software".into(),
            label: "Software H.264 (OpenH264)".into(),
        });
    }
}

#[cfg(target_os = "windows")]
fn mediafoundation_kind(vendor_id: u32) -> &'static str {
    match vendor_id {
        0x10de => "NVENC",
        0x8086 => "Quick Sync",
        0x1002 => "AMD",
        _ => "hardware",
    }
}

#[cfg(target_os = "windows")]
fn mediafoundation_id(clsid: &str, vendor_id: u32, adapter: &str) -> String {
    format!("mf:{clsid}:{vendor_id}:{adapter}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> Vec<EncoderOption> {
        vec![
            EncoderOption {
                id: "nvenc".into(),
                label: "NVIDIA GeForce RTX 4090 (NVENC)".into(),
            },
            EncoderOption {
                id: "vaapi:/dev/dri/renderD128".into(),
                label: "Intel (VA-API, /dev/dri/renderD128)".into(),
            },
            EncoderOption {
                id: "software".into(),
                label: "Software H.264 (OpenH264)".into(),
            },
        ]
    }

    #[test]
    fn an_exact_id_is_the_chosen_encoder() {
        let options = options();
        assert_eq!(
            select(Some("vaapi:/dev/dri/renderD128"), &options),
            Selection::Chosen {
                id: "vaapi:/dev/dri/renderD128".into(),
                label: "Intel (VA-API, /dev/dri/renderD128)".into(),
            }
        );
    }

    #[test]
    fn a_missing_or_automatic_id_is_automatic() {
        let options = options();
        assert_eq!(select(None, &options), Selection::Automatic);
        assert_eq!(select(Some(AUTOMATIC_ID), &options), Selection::Automatic);
        assert_eq!(
            select(Some("nvenc"), &[]),
            Selection::Automatic,
            "a stored GPU that is gone"
        );
        assert_eq!(
            select(Some("vaapi:/dev/dri/renderD999"), &options),
            Selection::Automatic,
            "another render node"
        );
    }

    #[test]
    fn each_id_maps_to_its_backend() {
        let chosen = |id: &str| Selection::Chosen {
            id: id.into(),
            label: String::new(),
        };
        assert_eq!(backend(&Selection::Automatic), VideoEncoderBackend::Auto);
        assert_eq!(backend(&chosen("nvenc")), VideoEncoderBackend::Nvenc);
        assert_eq!(
            backend(&chosen("vaapi:/dev/dri/renderD128")),
            VideoEncoderBackend::Vaapi
        );
        assert_eq!(backend(&chosen("software")), VideoEncoderBackend::Software);
        assert_eq!(
            backend(&chosen(
                "mf:{4d36e96c-e325-11ce-bfc1-08002be10318}:4318:NVIDIA GeForce RTX 4090"
            )),
            VideoEncoderBackend::Hardware,
            "an MFT is the hardware backend; its CLSID reorders the MFTs"
        );
        assert_eq!(
            backend(&chosen("unknown")),
            VideoEncoderBackend::Auto,
            "an id this build does not know is automatic"
        );
    }

    #[test]
    fn a_chosen_encoder_that_does_not_work_falls_back_to_automatic() {
        // Software is the one encoder whose absence is provable here without a GPU: no OpenH264
        // library is loaded in a unit test.
        let selection = Selection::Chosen {
            id: "software".into(),
            label: "Software H.264 (OpenH264)".into(),
        };
        if crate::openh264::loaded_version().is_none() {
            let (fallback, reason) = effective(&selection);
            assert_eq!(
                fallback,
                VideoEncoderBackend::Auto,
                "a failed pick uses the automatic order"
            );
            assert!(reason.unwrap().contains("OpenH264"));
        }
        assert_eq!(unavailable_reason(&Selection::Automatic), None);
        assert_eq!(
            effective(&Selection::Automatic),
            (VideoEncoderBackend::Auto, None)
        );
    }

    #[test]
    fn an_mft_id_round_trips_its_gpu() {
        let id = "mf:{b2b0d5f6-1d9a-4d5b-8e6a-3f7c2a1b0c9d}:4318:NVIDIA GeForce RTX 4090";
        match Kind::parse(id) {
            Some(Kind::MediaFoundation {
                clsid,
                vendor_id,
                adapter,
            }) => {
                assert!(clsid.starts_with('{'));
                assert_eq!(vendor_id, 4318);
                assert_eq!(adapter, "NVIDIA GeForce RTX 4090");
            }
            other => panic!("{other:?}"),
        }
    }
}
