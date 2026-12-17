//! Map colours. Orienteering maps are designed in CMYK and drawn in colour
//! priority order: colour 0 is on top of everything else.

/// Index into [`crate::Map::colors`]. Lower numbers are drawn on top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ColorId(pub u16);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cmyk {
    pub c: f32,
    pub m: f32,
    pub y: f32,
    pub k: f32,
}

impl Cmyk {
    pub const fn new(c: f32, m: f32, y: f32, k: f32) -> Self {
        Cmyk { c, m, y, k }
    }

    /// Converts to sRGB the way a print proof would look on screen.
    ///
    /// The naive `(1 - c) * (1 - k)` formula makes orienteering greens and
    /// yellows look neon. This polynomial approximates a real press profile.
    /// It comes from pdf.js's colour space module (Apache License 2.0,
    /// Copyright Mozilla Foundation).
    pub fn to_srgb(self) -> [u8; 3] {
        let (c, m, y, k) = (
            f64::from(self.c),
            f64::from(self.m),
            f64::from(self.y),
            f64::from(self.k),
        );
        let r = 255.0
            + c * (-4.387332384609988 * c
                + 54.48615194189176 * m
                + 18.82290502165302 * y
                + 212.25662451639585 * k
                - 285.2331026137004)
            + m * (1.7149763477362134 * m
                - 5.6096736904047315 * y
                - 17.873870861415444 * k
                - 5.497006427196366)
            + y * (-2.5217340131683033 * y - 21.248923337353073 * k + 17.5119270841813)
            + k * (-21.86122147463605 * k - 189.48180835922747);
        let g = 255.0
            + c * (8.841041422036149 * c
                + 60.118027045597366 * m
                + 6.871425592049007 * y
                + 31.159100130055922 * k
                - 79.2970844816548)
            + m * (-15.310361306967817 * m + 17.575251261109482 * y + 131.35250912493976 * k
                - 190.9453302588951)
            + y * (4.444339102852739 * y + 9.8632861493405 * k - 24.86741582555878)
            + k * (-20.737325471181034 * k - 187.80453709719578);
        let b = 255.0
            + c * (0.8842522430003296 * c + 8.078677503112928 * m + 30.89978309703729 * y
                - 0.23883238689178934 * k
                - 14.183576799673286)
            + m * (10.49593273432072 * m + 63.02378494754052 * y + 50.606957656360734 * k
                - 112.23884253719248)
            + y * (0.03296041114873217 * y + 115.60384449646641 * k - 193.58209356861505)
            + k * (-22.33816807309886 * k - 180.12613974708367);
        [clamp_u8(r), clamp_u8(g), clamp_u8(b)]
    }
}

fn clamp_u8(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    pub name: String,
    pub cmyk: Cmyk,
    /// 1.0 is fully opaque.
    pub opacity: f32,
}

impl Color {
    pub fn rgba(&self) -> [u8; 4] {
        let [r, g, b] = self.cmyk.to_srgb();
        [
            r,
            g,
            b,
            (self.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_black() {
        assert_eq!(Cmyk::new(0.0, 0.0, 0.0, 0.0).to_srgb(), [255, 255, 255]);
        let black = Cmyk::new(0.0, 0.0, 0.0, 1.0).to_srgb();
        assert!(black.iter().all(|&v| v < 60));
    }

    #[test]
    fn isom_green_is_not_neon() {
        // ISOM 2017-2 green: C76 Y91.
        let [r, g, b] = Cmyk::new(0.76, 0.0, 0.91, 0.0).to_srgb();
        assert!(g > r && g > b);
        assert!(g < 200, "green {g} is too bright");
    }
}
