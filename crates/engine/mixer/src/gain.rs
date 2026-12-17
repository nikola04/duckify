//! Softverska jačina sa glatkom promenom (bez "klikova").

use std::time::Duration;

/// Jačina u opsegu [0.0, 1.0] (linearna amplituda), menja se postepeno.
#[derive(Clone, Debug)]
pub struct Gain {
    _private: (),
}

impl Gain {
    /// `ramp`: koliko traje promena od 0 do 1 (npr. 50 ms). `sample_rate`/`channels`
    /// određuju korak po uzorku.
    pub fn new(initial: f32, ramp: Duration, sample_rate: u32, channels: u16) -> Self {
        let _ = (initial, ramp, sample_rate, channels);
        todo!("mixer nit")
    }

    /// Postavlja ciljnu jačinu; primenjuje se postepeno u `apply`.
    pub fn set_target(&mut self, volume: f32) {
        let _ = volume;
        todo!("mixer nit")
    }

    pub fn target(&self) -> f32 {
        todo!("mixer nit")
    }

    /// Množi interleaved uzorke trenutnom jačinom, uz rampu. Ne alocira.
    pub fn apply(&mut self, samples: &mut [f32]) {
        let _ = samples;
        todo!("mixer nit")
    }
}
