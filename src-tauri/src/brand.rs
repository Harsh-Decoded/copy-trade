//! The name of the app, read from brand/brand.json when it is built (decision 0009). Everything else that shows the
//! name takes it from here; ids and folders never do.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Brand {
    /// The window title and every name the person sees.
    pub product: String,
}

impl Brand {
    pub fn load() -> Self {
        serde_json::from_str(include_str!("../../brand/brand.json")).expect("brand/brand.json is checked by a test")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brand_file_can_be_used() {
        assert!(!Brand::load().product.is_empty());
    }
}
