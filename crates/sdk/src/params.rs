use serde_json::Value;

/// Typed access to call parameters, with error messages ready for the caller:
/// `let sysid = p.u8("sysid")?;` inside a handler returning `Result<_, String>`.
pub struct Params<'a>(pub &'a Value);

impl<'a> Params<'a> {
    pub fn raw(&self) -> &'a Value {
        self.0
    }
    pub fn get(&self, k: &str) -> Option<&'a Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }
    pub fn f64(&self, k: &str) -> Result<f64, String> {
        self.opt_f64(k).ok_or_else(|| format!("missing or non-numeric parameter '{k}'"))
    }
    pub fn opt_f64(&self, k: &str) -> Option<f64> {
        self.get(k).and_then(|v| v.as_f64())
    }
    pub fn f32(&self, k: &str) -> Result<f32, String> {
        self.f64(k).map(|v| v as f32)
    }
    pub fn u64(&self, k: &str) -> Result<u64, String> {
        self.f64(k).map(|v| v as u64)
    }
    pub fn u8(&self, k: &str) -> Result<u8, String> {
        let v = self.f64(k)?;
        if !(0.0..=255.0).contains(&v) {
            return Err(format!("parameter '{k}' out of range"));
        }
        Ok(v as u8)
    }
    pub fn str(&self, k: &str) -> Result<&'a str, String> {
        self.opt_str(k).ok_or_else(|| format!("missing parameter '{k}'"))
    }
    pub fn opt_str(&self, k: &str) -> Option<&'a str> {
        self.get(k).and_then(|v| v.as_str())
    }
    pub fn bool_or(&self, k: &str, d: bool) -> bool {
        self.get(k).and_then(|v| v.as_bool()).unwrap_or(d)
    }
    pub fn f64_or(&self, k: &str, d: f64) -> f64 {
        self.opt_f64(k).unwrap_or(d)
    }
}
