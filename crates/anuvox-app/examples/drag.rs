//! Drags files from a small window of its own onto whatever lies below, with a simulated
//! mouse. Only for the hidden test screen (tools/hidden-screen.sh), where KDE allows that.
//! usage: drag <distance to the right> <form> <text>...     the lines of what is dragged

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        io::Write,
        os::fd::AsFd,
        time::{Duration, Instant},
    };
    use wayland_client::{
        Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_buffer::WlBuffer,
            wl_compositor::WlCompositor,
            wl_data_device::WlDataDevice,
            wl_data_device_manager::{DndAction, WlDataDeviceManager},
            wl_data_source::{self, WlDataSource},
            wl_pointer::{self, WlPointer},
            wl_registry::WlRegistry,
            wl_seat::WlSeat,
            wl_shm::{Format, WlShm},
            wl_shm_pool::WlShmPool,
            wl_surface::WlSurface,
        },
    };
    use wayland_protocols::xdg::shell::client::{
        xdg_surface::{self, XdgSurface},
        xdg_toplevel::XdgToplevel,
        xdg_wm_base::{self, XdgWmBase},
    };
    use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;

    const SIZE: i32 = 160;

    #[derive(Default)]
    struct State {
        ready: bool,
        /// Where the mouse is on the own window, if it is.
        inside: bool,
        pressed: Option<u32>,
        taken_as: Option<String>,
        text: String,
        finished: Option<bool>,
    }

    fn settle(queue: &mut EventQueue<State>, state: &mut State, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            queue.roundtrip(state).expect("the test screen is gone");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let distance: f64 = args[0].parse().expect("a distance");
        let connection = Connection::connect_to_env().expect("no test screen");
        let (globals, mut queue) = registry_queue_init::<State>(&connection).unwrap();
        let q = queue.handle();
        let mut state = State { text: args[2..].iter().map(|l| format!("{l}\r\n")).collect(), ..Default::default() };
        let compositor: WlCompositor = globals.bind(&q, 1..=4, ()).unwrap();
        let shm: WlShm = globals.bind(&q, 1..=1, ()).unwrap();
        let shell: XdgWmBase = globals.bind(&q, 1..=1, ()).unwrap();
        let seat: WlSeat = globals.bind(&q, 1..=5, ()).unwrap();
        let manager: WlDataDeviceManager = globals.bind(&q, 3..=3, ()).unwrap();
        let mouse: OrgKdeKwinFakeInput = globals.bind(&q, 3..=4, ()).expect("no simulated mouse here");
        mouse.authenticate("anuvox".into(), "test of dropping files".into());
        mouse.pointer_motion_absolute(1.0, 1.0);
        settle(&mut queue, &mut state, 300);
        let pointer = seat.get_pointer(&q, ());
        let device = manager.get_data_device(&seat, &q, ());

        let surface = compositor.create_surface(&q, ());
        let window = shell.get_xdg_surface(&surface, &q, ());
        let top = window.get_toplevel(&q, ());
        top.set_title("drag".into());
        surface.commit();
        while !state.ready {
            queue.blocking_dispatch(&mut state).unwrap();
        }
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&vec![0x80; (SIZE * SIZE * 4) as usize]).unwrap();
        let pool = shm.create_pool(file.as_fd(), SIZE * SIZE * 4, &q, ());
        surface.attach(Some(&pool.create_buffer(0, SIZE, SIZE, SIZE * 4, Format::Xrgb8888, &q, ())), 0, 0);
        surface.damage(0, 0, SIZE, SIZE);
        surface.commit();
        settle(&mut queue, &mut state, 500);

        // Nobody tells a window where it is, so the mouse looks for it.
        let (mut x, mut y) = (20.0, 20.0);
        while !state.inside {
            x += 60.0;
            if x > 2500.0 {
                (x, y) = (20.0, y + 60.0);
            }
            assert!(y < 1600.0, "the mouse does not find the window");
            mouse.pointer_motion_absolute(x, y);
            queue.roundtrip(&mut state).unwrap();
            settle(&mut queue, &mut state, 12);
        }
        mouse.pointer_motion_absolute(x + 5.0, y + 5.0);
        const LEFT: u32 = 0x110;
        mouse.button(LEFT, 1);
        settle(&mut queue, &mut state, 200);
        let serial = state.pressed.expect("the press does not arrive");
        let source = manager.create_data_source(&q, ());
        source.offer(args[1].clone());
        source.set_actions(DndAction::Copy | DndAction::Move);
        device.start_drag(Some(&source), &surface, None, serial);
        for i in 1..=20 {
            mouse.pointer_motion_absolute(x + distance * f64::from(i) / 20.0, y + 5.0);
            settle(&mut queue, &mut state, 30);
        }
        println!("over the target, taken as {:?}", state.taken_as);
        settle(&mut queue, &mut state, 900);
        mouse.button(LEFT, 0);
        let end = Instant::now() + Duration::from_secs(5);
        while state.finished.is_none() && Instant::now() < end {
            settle(&mut queue, &mut state, 20);
        }
        println!(
            "{}",
            match state.finished {
                Some(true) => "dropped and finished",
                Some(false) => "refused",
                None => "no answer",
            }
        );
        pointer.release();
        std::process::exit(i32::from(state.finished != Some(true)));
    }

    impl Dispatch<WlPointer, ()> for State {
        fn event(s: &mut Self, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            match e {
                wl_pointer::Event::Enter { .. } => s.inside = true,
                wl_pointer::Event::Leave { .. } => s.inside = false,
                wl_pointer::Event::Button { serial, state, .. } if u32::from(state) == 1 => s.pressed = Some(serial),
                _ => {}
            }
        }
    }
    impl Dispatch<WlDataSource, ()> for State {
        fn event(s: &mut Self, _: &WlDataSource, e: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            match e {
                wl_data_source::Event::Target { mime_type } => s.taken_as = mime_type,
                wl_data_source::Event::Send { fd, .. } => std::fs::File::from(fd).write_all(s.text.as_bytes()).unwrap(),
                // KDE says this also after "cancelled"; what came first counts.
                wl_data_source::Event::DndFinished => drop(s.finished.get_or_insert(true)),
                wl_data_source::Event::Cancelled => drop(s.finished.get_or_insert(false)),
                _ => {}
            }
        }
    }
    impl Dispatch<XdgWmBase, ()> for State {
        fn event(_: &mut Self, shell: &XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let xdg_wm_base::Event::Ping { serial } = e {
                shell.pong(serial)
            }
        }
    }
    impl Dispatch<XdgSurface, ()> for State {
        fn event(s: &mut Self, window: &XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let xdg_surface::Event::Configure { serial } = e {
                window.ack_configure(serial);
                s.ready = true;
            }
        }
    }
    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<WlDataDevice, ()> for State {
        fn event(_: &mut Self, _: &WlDataDevice, _: <WlDataDevice as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        wayland_client::event_created_child!(State, WlDataDevice, [0 => (wayland_client::protocol::wl_data_offer::WlDataOffer, ())]);
    }
    delegate_noop!(State: ignore wayland_client::protocol::wl_data_offer::WlDataOffer);
    delegate_noop!(State: ignore WlBuffer);
    delegate_noop!(State: ignore WlCompositor);
    delegate_noop!(State: ignore WlDataDeviceManager);
    delegate_noop!(State: ignore WlSeat);
    delegate_noop!(State: ignore WlShm);
    delegate_noop!(State: ignore WlShmPool);
    delegate_noop!(State: ignore WlSurface);
    delegate_noop!(State: ignore XdgToplevel);
    delegate_noop!(State: ignore OrgKdeKwinFakeInput);
}
