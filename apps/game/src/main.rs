use bevy::prelude::{App, AppExit, Startup};

fn main() -> AppExit {
    App::new().add_systems(Startup, hello_world).run()
}

fn hello_world() {
    println!("Hello, Bevy!");
}
