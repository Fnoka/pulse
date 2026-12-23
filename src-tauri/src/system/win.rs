//! Mesures spécifiques à Windows, sans droits administrateur :
//! - PDH « GPU Engine » / « GPU Adapter Memory » : utilisation GPU et VRAM (tous fabricants)
//! - DXGI : nom des GPU et VRAM totale
//! - D3DKMT (perfdata) : température GPU et fréquences — la source du Gestionnaire des tâches
//! - PDH « Processor Information » : fréquence CPU effective
use super::{physical_adapters, GpuInfo, HardwareId};
use std::collections::{HashMap, HashSet};
use windows::core::{PCWSTR, HSTRING};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::System::Performance::*;

const PDH_MORE_DATA: u32 = 0x800007D2;

// Dans windows 0.58, les handles PDH sont de simples `isize`.
#[allow(non_camel_case_types)]
type PDH_HQUERY = isize;
#[allow(non_camel_case_types)]
type PDH_HCOUNTER = isize;

struct Adapter {
    name: String,
    hardware: HardwareId,
    luid: LUID,
    luid_key: String,
    vram_total: u64,
}

pub struct Sample {
    pub cpu_performance_pct: Option<f64>,
    pub gpus: Vec<GpuInfo>,
    pub gpu_by_pid: HashMap<u32, f32>,
}

pub struct Collector {
    query: Option<PDH_HQUERY>,
    gpu_engine: Option<PDH_HCOUNTER>,
    gpu_mem: Option<PDH_HCOUNTER>,
    cpu_perf: Option<PDH_HCOUNTER>,
    adapters: Vec<Adapter>,
    /// Cartes pour lesquelles Windows a déjà publié des compteurs (donc réelles).
    measured: HashSet<String>,
}

unsafe impl Send for Collector {}

fn luid_key(l: &LUID) -> String {
    format!("luid_0x{:08x}_0x{:08x}", l.HighPart as u32, l.LowPart)
}

fn enumerate_adapters() -> Vec<Adapter> {
    let mut out = vec![];
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        let mut i = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let len = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_string();
            // Le « Microsoft Basic Render Driver » n'est pas un vrai GPU.
            if name.contains("Microsoft Basic Render") {
                continue;
            }
            if out.iter().any(|a: &Adapter| a.luid.LowPart == desc.AdapterLuid.LowPart && a.luid.HighPart == desc.AdapterLuid.HighPart) {
                continue;
            }
            out.push(Adapter {
                name,
                hardware: (desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision),
                luid: desc.AdapterLuid,
                luid_key: luid_key(&desc.AdapterLuid),
                vram_total: desc.DedicatedVideoMemory as u64,
            });
        }
    }
    out
}

unsafe fn add_counter(q: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let mut c: PDH_HCOUNTER = 0;
    let p = HSTRING::from(path);
    let status = PdhAddEnglishCounterW(q, PCWSTR(p.as_ptr()), 0, &mut c);
    if status == 0 { Some(c) } else { None }
}

unsafe fn read_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let mut size = 0u32;
    let mut count = 0u32;
    let status = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
    if status != PDH_MORE_DATA || size == 0 {
        return vec![];
    }
    // Tampon aligné sur 8 octets pour les doubles.
    let mut buf = vec![0u64; (size as usize + 7) / 8 + 1];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    let status = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items));
    if status != 0 {
        return vec![];
    }
    let slice = std::slice::from_raw_parts(items, count as usize);
    slice
        .iter()
        .filter(|it| it.FmtValue.CStatus == 0)
        .map(|it| {
            let name = it.szName.to_string().unwrap_or_default();
            (name, it.FmtValue.Anonymous.doubleValue)
        })
        .collect()
}

unsafe fn read_single(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut v: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
    let status = PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut v);
    if status == 0 && v.CStatus == 0 {
        Some(v.Anonymous.doubleValue)
    } else {
        None
    }
}

/// Température (°C) et fréquences via D3DKMT. Renvoie (temp, core_mhz, mem_mhz).
fn kmt_perf(luid: LUID) -> (Option<f32>, Option<u64>, Option<u64>) {
    use windows::Wdk::Graphics::Direct3D::*;
    unsafe {
        let mut open: D3DKMT_OPENADAPTERFROMLUID = std::mem::zeroed();
        open.AdapterLuid = luid;
        if D3DKMTOpenAdapterFromLuid(&mut open).0 < 0 {
            return (None, None, None);
        }
        let mut perf: D3DKMT_ADAPTER_PERFDATA = std::mem::zeroed();
        perf.PhysicalAdapterIndex = 0;
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: &mut perf as *mut _ as *mut core::ffi::c_void,
            PrivateDriverDataSize: std::mem::size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let ok = D3DKMTQueryAdapterInfo(&mut q).0 >= 0;
        // Le pilote rapporte la température en dixièmes de degré ; 0 = non fournie.
        let temp = if ok && perf.Temperature > 0 && perf.Temperature < 1500 {
            Some(perf.Temperature as f32 / 10.0)
        } else {
            None
        };
        let mem = if ok && perf.MemoryFrequency > 0 {
            Some(perf.MemoryFrequency / 1_000_000)
        } else {
            None
        };

        let mut node: D3DKMT_NODE_PERFDATA = std::mem::zeroed();
        node.NodeOrdinal = 0;
        node.PhysicalAdapterIndex = 0;
        let mut qn = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_NODEPERFDATA,
            pPrivateDriverData: &mut node as *mut _ as *mut core::ffi::c_void,
            PrivateDriverDataSize: std::mem::size_of::<D3DKMT_NODE_PERFDATA>() as u32,
        };
        let core = if D3DKMTQueryAdapterInfo(&mut qn).0 >= 0 && node.Frequency > 0 {
            Some(node.Frequency / 1_000_000)
        } else {
            None
        };

        let close = D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter };
        let _ = D3DKMTCloseAdapter(&close);
        (temp, core, mem)
    }
}

impl Collector {
    pub fn new() -> Self {
        let adapters = enumerate_adapters();
        unsafe {
            let mut q: PDH_HQUERY = 0;
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return Collector { query: None, gpu_engine: None, gpu_mem: None, cpu_perf: None, adapters, measured: HashSet::new() };
            }
            let gpu_engine = add_counter(q, r"\GPU Engine(*)\Utilization Percentage");
            let gpu_mem = add_counter(q, r"\GPU Adapter Memory(*)\Dedicated Usage");
            let cpu_perf = add_counter(q, r"\Processor Information(_Total)\% Processor Performance");
            let _ = PdhCollectQueryData(q);
            Collector { query: Some(q), gpu_engine, gpu_mem, cpu_perf, adapters, measured: HashSet::new() }
        }
    }

    pub fn sample(&mut self) -> Sample {
        let mut cpu_performance_pct = None;
        let mut usage_by_luid: HashMap<String, f64> = HashMap::new();
        let mut by_pid_engine: HashMap<(u32, String), f64> = HashMap::new();
        let mut mem_by_luid: HashMap<String, f64> = HashMap::new();
        unsafe {
            if let Some(q) = self.query {
                if PdhCollectQueryData(q) == 0 {
                    if let Some(c) = self.cpu_perf {
                        cpu_performance_pct = read_single(c).filter(|v| *v > 0.0);
                    }
                    if let Some(c) = self.gpu_engine {
                        // Instance : pid_X_luid_0x..._0x..._phys_0_eng_N_engtype_3D
                        let mut per_engine: HashMap<String, f64> = HashMap::new();
                        for (name, v) in read_array(c) {
                            let lname = name.to_lowercase();
                            let Some(lpos) = lname.find("luid_") else { continue };
                            let luid: String = lname[lpos..].splitn(4, '_').take(3).collect::<Vec<_>>().join("_");
                            let engtype = lname.rsplit("engtype_").next().unwrap_or("").to_string();
                            if let Some(pid) = lname.strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|p| p.parse().ok()) {
                                *by_pid_engine.entry((pid, engtype.clone())).or_default() += v;
                            }
                            *per_engine.entry(format!("{luid}|{engtype}")).or_default() += v;
                        }
                        for (k, v) in per_engine {
                            let luid = k.split('|').next().unwrap_or("").to_string();
                            let e = usage_by_luid.entry(luid).or_insert(0.0);
                            if v > *e {
                                *e = v;
                            }
                        }
                    }
                    if let Some(c) = self.gpu_mem {
                        for (name, v) in read_array(c) {
                            let lname = name.to_lowercase();
                            let Some(lpos) = lname.find("luid_") else { continue };
                            let luid: String = lname[lpos..].splitn(4, '_').take(3).collect::<Vec<_>>().join("_");
                            *mem_by_luid.entry(luid).or_default() += v;
                        }
                    }
                }
            }
        }
        self.measured.extend(usage_by_luid.keys().chain(mem_by_luid.keys()).cloned());
        let candidates: Vec<(HardwareId, bool)> =
            self.adapters.iter().map(|a| (a.hardware, self.measured.contains(&a.luid_key))).collect();
        let gpus = physical_adapters(&candidates)
            .into_iter()
            .map(|i| {
                let a = &self.adapters[i];
                let (temp, core, mem) = kmt_perf(a.luid);
                GpuInfo {
                    name: a.name.clone(),
                    usage: usage_by_luid.get(&a.luid_key).map(|v| v.clamp(0.0, 100.0) as f32),
                    temperature_c: temp,
                    vram_used: mem_by_luid.get(&a.luid_key).map(|v| *v as u64),
                    vram_total: if a.vram_total > 0 { Some(a.vram_total) } else { None },
                    core_mhz: core,
                    memory_mhz: mem,
                }
            })
            .collect();
        // Comme le Gestionnaire des tâches : le moteur le plus sollicité (3D, vidéo…) fait foi.
        let mut gpu_by_pid: HashMap<u32, f32> = HashMap::new();
        for ((pid, _), v) in by_pid_engine {
            let e = gpu_by_pid.entry(pid).or_insert(0.0);
            *e = e.max(v.clamp(0.0, 100.0) as f32);
        }
        Sample { cpu_performance_pct, gpus, gpu_by_pid }
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        if let Some(q) = self.query.take() {
            unsafe {
                let _ = PdhCloseQuery(q);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une mesure revient souvent, même pendant un jeu : elle doit rester brève.
    #[test]
    fn sampling_is_brief() {
        let mut c = Collector::new();
        c.sample();
        let t = std::time::Instant::now();
        for _ in 0..10 {
            c.sample();
        }
        let each = t.elapsed() / 10;
        println!("mesure de la carte graphique : {each:?}");
        assert!(each.as_millis() < 250, "{each:?}");
    }
}
