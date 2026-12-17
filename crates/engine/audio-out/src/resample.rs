//! Strategy: konverzija sample rate-a.

/// Pretvara interleaved uzorke iz ulaznog u izlazni sample rate.
pub trait Resampler: Send {
    /// Dodaje konvertovane uzorke na kraj `output`. Ne sme da se zove iz real-time niti.
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>);
    /// Briše interno stanje (posle seek-a / clear-a).
    fn reset(&mut self);
}

/// Kad se sample rate poklapa.
#[derive(Clone, Copy, Debug, Default)]
pub struct Passthrough;

impl Resampler for Passthrough {
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        output.extend_from_slice(input);
    }

    fn reset(&mut self) {}
}
