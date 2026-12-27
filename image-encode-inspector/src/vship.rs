//! Scores on the graphics card with Vship (libvship.dll, which FFVship comes with), handed the pixels directly.
//! The declarations are those of VshipAPI.h and VshipColor.h of version 5.

use crate::{failed, Error};
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null;

/// libvship: in a "vship" folder of the inspector, or in an FFVship folder next to the inspector's own.
pub fn find(root: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "libvship.dll" } else { "libvship.so" };
    let mut folders: Vec<PathBuf> = std::fs::read_dir(root.parent()?).into_iter().flatten().flatten().map(|e| e.path()).collect();
    folders.retain(|f| f.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("ffvship")));
    folders.sort(); // "FFVship" is before "FFVship_backup"
    folders.insert(0, root.join("vship"));
    folders.into_iter().map(|f| f.join(name)).find(|f| f.is_file())
}

#[repr(C)]
struct Version {
    major: c_int,
    minor: c_int,
    patch: c_int,
    backend: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Colorspace {
    width: i64,
    height: i64,
    target_width: i64,
    target_height: i64,
    sample: c_int,
    range: c_int,
    subsampling: [c_int; 2],
    chroma_location: c_int,
    color_family: c_int,
    matrix: c_int,
    transfer: c_int,
    primaries: c_int,
    crop: [c_int; 4],
}

#[repr(C)]
struct InitSsimulacra2 {
    kind: c_int,
    colors: [Colorspace; 2],
    gpu: c_int,
}

#[repr(C)]
struct InitButteraugli {
    kind: c_int,
    colors: [Colorspace; 2],
    q_norm: c_int,
    intensity: f32,
    gpu: c_int,
}

#[repr(C)]
struct InitCvvdp {
    kind: c_int,
    colors: [Colorspace; 2],
    fps: f32,
    resize_to_display: bool,
    display: *const c_char,
    display_file: *const c_char,
    gpu: c_int,
}

/// The largest of the three score structs; SSIMULACRA 2 and CVVDP write only the first value.
#[repr(C)]
struct Values {
    kind: c_int,
    values: [f64; 3],
    map: *const u8,
    map_stride: i64,
}

#[repr(C)]
struct ValueAndMap {
    kind: c_int,
    value: f64,
    map: *const u8,
    map_stride: i64,
}

type Handle = *mut c_void;
type Planes = *const *const u8;
type Init = unsafe extern "C" fn(*mut Handle, *mut c_void) -> c_int;
type Compute = unsafe extern "C" fn(Handle, *mut c_void, Planes, Planes, *const i64, *const i64) -> c_int;
type Free = unsafe extern "C" fn(Handle) -> c_int;
type Message = unsafe extern "C" fn(*mut c_char, c_int) -> c_int;

pub struct Vship {
    init: Init,
    compute: Compute,
    free: Free,
    message: Message,
    /// "Vship 5.1.2 CUDA"
    pub name: String,
    _library: Library,
}

pub struct Scores {
    pub ssimulacra2: f64,
    /// the 3-norm; 0: the same, 1: about where a difference becomes visible
    pub butteraugli: Option<f64>,
    /// in JOD; 10: the same
    pub cvvdp: Option<f64>,
}

/// The planes of an RGB image, one after the other.
pub struct Planar {
    data: Vec<u8>,
    w: usize,
    h: usize,
}

impl Planar {
    pub fn new(rgb: &[u8], w: usize, h: usize) -> Planar {
        let data = (0..3).flat_map(|c| rgb.iter().skip(c).step_by(3).copied()).collect();
        Planar { data, w, h }
    }

    fn planes(&self) -> [*const u8; 3] {
        [0, 1, 2].map(|c| self.data[c * self.w * self.h..].as_ptr())
    }
}

impl Vship {
    pub fn load(path: &Path) -> Result<Vship, String> {
        // SAFETY: the functions are declared as in the header of version 5, and the version is checked before any use
        unsafe {
            let library = Library::new(path).map_err(|e| e.to_string())?;
            fn get<T: Copy>(library: &Library, name: &str) -> Result<T, String> {
                let symbol: Result<Symbol<T>, _> = unsafe { library.get(name.as_bytes()) };
                symbol.map(|s| *s).map_err(|_| format!("it has no {name}: version 5 is needed"))
            }
            let version = get::<unsafe extern "C" fn() -> Version>(&library, "Vship_GetVersion")?();
            let backend = ["HIP", "CUDA", "Vulkan", "CPU"].get(version.backend as usize).unwrap_or(&"");
            let name = format!("Vship {}.{}.{} {backend}", version.major, version.minor, version.patch);
            if version.major != 5 {
                return Err(format!("{name} is not version 5"));
            }
            let vship = Vship {
                init: get(&library, "Vship_InitHandler")?,
                compute: get(&library, "Vship_ComputeHandler")?,
                free: get(&library, "Vship_FreeHandler")?,
                message: get(&library, "Vship_GetDetailedLastError")?,
                name,
                _library: library,
            };
            let check = get::<unsafe extern "C" fn(c_int) -> c_int>(&vship._library, "Vship_GPUFullCheck")?;
            vship.done(check(0)).map_err(|e| e.message)?;
            Ok(vship)
        }
    }

    fn done(&self, code: c_int) -> Result<(), Error> {
        if code == 0 {
            return Ok(());
        }
        let mut text = [0u8; 1024];
        // SAFETY: it writes at most the given length
        unsafe { (self.message)(text.as_mut_ptr().cast(), text.len() as c_int) };
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        let text = String::from_utf8_lossy(&text[..end]);
        let text = text.lines().next().unwrap_or_default().trim();
        Err(failed(if text.is_empty() { format!("{}: error {code}", self.name) } else { format!("{}: {text}", self.name) }))
    }

    /// Runs one metric. The memory on the card is given back afterwards, so that nothing is held while idle.
    fn run<I, S>(&self, mut init: I, mut out: S, a: &Planar, b: &Planar) -> Result<S, Error> {
        let mut handle: Handle = std::ptr::null_mut();
        let stride = [a.w as i64; 3];
        // SAFETY: both structs are laid out as `kind` says, and the planes are w * h bytes each
        unsafe {
            self.done((self.init)(&mut handle, (&raw mut init).cast()))?;
            let result = self.done((self.compute)(handle, (&raw mut out).cast(), a.planes().as_ptr(), b.planes().as_ptr(), stride.as_ptr(), stride.as_ptr()));
            (self.free)(handle);
            result.map(|_| out)
        }
    }

    /// `b` has the size of `a`. Only SSIMULACRA 2 has to work: Butteraugli and CVVDP need more memory on the card.
    pub fn score(&self, a: &Planar, b: &Planar, cancelled: &dyn Fn() -> bool) -> Result<Scores, Error> {
        assert!((a.w, a.h, a.data.len()) == (b.w, b.h, a.w * a.h * 3) && b.data.len() == a.data.len());
        let srgb = Colorspace {
            width: a.w as i64,
            height: a.h as i64,
            target_width: -1,
            target_height: -1,
            sample: 2, // 8 bits
            range: 1,  // full
            subsampling: [0, 0],
            chroma_location: 0,
            color_family: 1,
            matrix: 0, // RGB
            transfer: 13,
            primaries: 1,
            crop: [0; 4],
        };
        let colors = [srgb; 2];
        let map = || ValueAndMap { kind: 6, value: 0.0, map: null(), map_stride: 0 };
        let ssimulacra2 = self.run(InitSsimulacra2 { kind: 1, colors, gpu: 0 }, ValueAndMap { kind: 4, ..map() }, a, b)?.value;
        // the defaults of FFVship: 203 nits; a Full HD display. One frame has no motion
        let butteraugli = || self.run(InitButteraugli { kind: 2, colors, q_norm: 2, intensity: 203.0, gpu: 0 }, Values { kind: 5, values: [0.0; 3], map: null(), map_stride: 0 }, a, b);
        let cvvdp = || self.run(InitCvvdp { kind: 3, colors, fps: 1.0, resize_to_display: false, display: c"standard_fhd".as_ptr(), display_file: null(), gpu: 0 }, map(), a, b);
        Ok(Scores {
            ssimulacra2,
            butteraugli: if cancelled() { None } else { butteraugli().ok().map(|s| s.values[1]) },
            cvvdp: if cancelled() { None } else { cvvdp().ok().map(|s| s.value) },
        })
    }
}
