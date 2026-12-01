//! PID autotune in the live settings: pick a tuning rule, run the relay test, and write the
//! tuned gains back to the circuit as one undo step.

use egui::Ui;
use fluidcraft_model::{Command, ComponentId, ComponentKind};
use fluidcraft_sim::{Autotune, TuningRule};

use crate::FluidApp;

impl FluidApp {
    /// The autotune row of a controller's live settings.
    pub(crate) fn autotune_controls(&mut self, ui: &mut Ui, id: ComponentId) {
        let Some(s) = &mut self.sim else { return };
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Autotune").strong());
        let state = s.sim.autotune(id);
        let running = matches!(state, Some(Autotune::Running { .. }));
        ui.add_enabled_ui(!running, |ui| {
            egui::ComboBox::from_id_salt(("autotune_rule", id.0))
                .selected_text(self.autotune_rule.label())
                .show_ui(ui, |ui| {
                    for rule in TuningRule::ALL {
                        ui.selectable_value(&mut self.autotune_rule, rule, rule.label());
                    }
                });
        });
        if running {
            if ui
                .button("Cancel autotune")
                .on_hover_text("Stop the test; the controller keeps its gains")
                .clicked()
            {
                s.sim.cancel_autotune(id);
                self.status = "Autotune cancelled.".into();
            }
        } else if ui
            .button("Autotune")
            .on_hover_text(
                "Relay test: the output switches around its present value until the loop \
                 oscillates steadily; the gains follow from that oscillation's size and period",
            )
            .clicked()
        {
            if s.sim.start_autotune(id, self.autotune_rule) {
                self.status = "Autotune: relay test running.".into();
            } else {
                self.status = "Autotune needs X and Y wired into a loop.".into();
            }
        }
        let note = match &state {
            Some(Autotune::Running { cycles }) => {
                format!("Relay test: {cycles} cycles so far. Let it run.")
            }
            Some(Autotune::Done { ku, tu, .. }) => {
                format!("Tuned from Ku = {ku:.3}, Tu = {tu:.3} s.")
            }
            Some(Autotune::Failed(why)) => format!("Not tuned: {why}."),
            None => "Run it with the loop near its working point.".into(),
        };
        ui.label(egui::RichText::new(note).small().weak());
    }

    /// Write the gains of finished autotunes into the circuit (one undo step each) and say
    /// how they ended.
    pub(crate) fn apply_autotunes(&mut self) {
        let Some(s) = &mut self.sim else { return };
        for (id, outcome) in s.sim.take_autotunes() {
            match outcome {
                Autotune::Done {
                    kp: new_kp,
                    ki: new_ki,
                    kd: new_kd,
                    ..
                } => {
                    let Some(c) = self.editor.doc.component(id) else {
                        continue;
                    };
                    let mut kind = c.kind.clone();
                    if let ComponentKind::Controller { kp, ki, kd, .. } = &mut kind {
                        *kp = new_kp;
                        *ki = new_ki;
                        *kd = new_kd;
                    }
                    self.status = match self.editor.execute(Command::SetKind { id, kind }) {
                        Ok(_) => format!(
                            "Autotuned: Kp {new_kp:.3}, Ki {new_ki:.3}, Kd {new_kd:.4} (undo to go back)."
                        ),
                        Err(e) => format!("Autotune: gains not saved: {e}."),
                    };
                }
                Autotune::Failed(why) => self.status = format!("Autotune failed: {why}."),
                Autotune::Running { .. } => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use fluidcraft_model::ComponentKind;
    use fluidcraft_sim::TuningRule;

    use crate::FluidApp;

    #[test]
    fn a_finished_autotune_writes_its_gains_as_one_undo_step() {
        let mut app = FluidApp::new();
        let (_, doc) = fluidcraft_model::examples::all()
            .into_iter()
            .find(|(name, _)| name.starts_with("Closed-loop"))
            .expect("the example");
        app.load(doc, None);
        let pid = app
            .editor
            .doc
            .components
            .iter()
            .find(|c| matches!(c.kind, ComponentKind::Controller { .. }))
            .map(|c| c.id)
            .expect("controller");
        let before = app.editor.doc.component(pid).map(|c| c.kind.clone());
        app.start_simulation();
        let Some(s) = &mut app.sim else {
            panic!("simulating")
        };
        s.sim.advance(2.0);
        assert!(s.sim.start_autotune(pid, TuningRule::NoOvershoot));
        for _ in 0..300 {
            if let Some(s) = &mut app.sim {
                s.sim.advance(0.1);
            }
            app.apply_autotunes();
            if app.status.starts_with("Autotune") {
                break;
            }
        }
        assert!(app.status.starts_with("Autotuned"), "{}", app.status);
        let after = app.editor.doc.component(pid).map(|c| c.kind.clone());
        assert_ne!(before, after);
        app.stop_simulation();
        app.undo();
        let undone = app.editor.doc.component(pid).map(|c| c.kind.clone());
        assert_eq!(before, undone);
    }
}
