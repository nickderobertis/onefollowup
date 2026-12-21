//! The hooks a world's configuration names on its `PATH`, and what the preparing one prints.

use serde_json::{Value, json};

use crate::world::World;

/// The configuration of a host with both hooks on `PATH`.
pub const HOOKED: &str = "host_label: build-host-1\nhooks:\n  batch_preparing: [inputs-hook]\n  batch_settled: [settled-hook]\n";

/// The hooks: each logs its stdin, and the preparing hook prints `inputs.json`.
pub fn hooks(world: &World) {
    let root = world.shell_root();
    world.script(
        "inputs-hook",
        &format!(
            "cat >> {root}/preparing.log\necho >> {root}/preparing.log\ncat {root}/inputs.json"
        ),
    );
    world.script(
        "settled-hook",
        &format!("cat >> {root}/settled.log\necho >> {root}/settled.log"),
    );
}

/// What the preparing hook prints next.
pub fn inputs(world: &World, inputs: &Value) {
    std::fs::write(
        world.root.join("inputs.json"),
        json!({"schema_version": 1, "inputs": inputs}).to_string(),
    )
    .expect("written");
}
