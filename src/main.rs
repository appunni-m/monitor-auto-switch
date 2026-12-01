#![deny(unsafe_op_in_unsafe_fn)]

use std::{
    env,
    error::Error,
    io::{self, BufRead, Write},
    process,
};

const INPUT_SOURCE_VCP: u8 = 0x60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InputSource {
    code: u8,
    name: &'static str,
}

impl InputSource {
    const OPTIONS: [Self; 3] = [
        Self {
            code: 0x1b,
            name: "USB-C",
        },
        Self {
            code: 0x11,
            name: "HDMI 1",
        },
        Self {
            code: 0x12,
            name: "HDMI 2",
        },
    ];

    fn parse(value: &str) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "hdmi1" => Ok(Self {
                code: 0x11,
                name: "HDMI 1",
            }),
            "hdmi2" => Ok(Self {
                code: 0x12,
                name: "HDMI 2",
            }),
            "usb-c" | "usbc" => Ok(Self {
                code: 0x1b,
                name: "USB-C",
            }),
            _ => Err(format!(
                "unsupported input {value:?}; choose hdmi1, hdmi2, or usb-c"
            )),
        }
    }

    fn cli_name(self) -> &'static str {
        match self.code {
            0x11 => "hdmi1",
            0x12 => "hdmi2",
            _ => "usb-c",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DisplayAssignment {
    // None means the user intentionally chose one source for every display.
    display_index: Option<usize>,
    source: InputSource,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return run_interactive().map_err(Into::into);
    }
    if args[0] == "--help" || args[0] == "-h" {
        print_usage();
        return Ok(());
    }
    let mut actions = CliActions::new()?;
    match args[0].as_str() {
        "switch" if args.len() == 2 => {
            let assignments = parse_assignments(&args[1])?;
            println!("{}", actions.switch(&assignments)?);
        }
        "watch" if args.len() == 2 || args.len() == 3 => {
            let assignments = parse_assignments(&args[1])?;
            let dry_run = args.get(2).is_some_and(|value| value == "--dry-run");
            if args.len() == 3 && !dry_run {
                return Err(invalid_args().into());
            }
            actions.watch(&assignments, dry_run)?;
        }
        "startup" if args.len() == 2 && args[1] == "stop" => {
            println!("{}", actions.stop()?);
        }
        "startup" if args.len() == 2 && args[1] == "deregister" => {
            println!("{}", actions.deregister()?);
        }
        "startup" if args.len() == 2 && args[1] == "status" => {
            println!("{}", actions.status()?);
        }
        "startup" if args.len() == 3 && args[1] == "register" => {
            let assignments = parse_assignments(&args[2])?;
            println!("{}", actions.register(&assignments)?);
        }
        "uninstall" if args.len() == 1 || (args.len() == 2 && args[1] == "--yes") => {
            let approved = args.get(1).is_some_and(|arg| arg == "--yes")
                || confirm_uninstall(&mut io::stdin().lock(), &mut io::stdout().lock())?;
            if approved {
                println!("{}", actions.uninstall()?);
            } else {
                println!("Uninstall cancelled.");
            }
        }
        _ if args.len() == 1 => {
            let assignments = parse_assignments(&args[0])?;
            println!("{}", actions.switch(&assignments)?);
        }
        _ => return Err(invalid_args().into()),
    }
    Ok(())
}

fn print_usage() {
    println!(
        "Usage:\n\
         monitor-switch                         open the interactive menu\n\
         monitor-switch switch <all=input|index=input,...>\n\
         monitor-switch watch <all=input|index=input,...> [--dry-run]\n\
         monitor-switch startup register <all=input|index=input,...>\n\
         monitor-switch startup stop|deregister|status\n\
         monitor-switch uninstall [--yes]\n\
         The watcher listens only for Logitech Bolt USB receiver 046d:c548."
    );
}

fn invalid_args() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid arguments; run monitor-switch --help",
    )
}

fn parse_source(value: &str) -> io::Result<InputSource> {
    InputSource::parse(value)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))
}

fn parse_assignments(value: &str) -> io::Result<Vec<DisplayAssignment>> {
    let mut assignments = Vec::new();
    let mut broadcast = false;
    for part in value.split(',') {
        let (target, source) = part.split_once('=').ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "choose a display with index=input, or explicitly use all=input",
            )
        })?;
        let display_index = if target.eq_ignore_ascii_case("all") {
            if broadcast || !assignments.is_empty() || value.contains(',') {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "all=input must be the only assignment",
                ));
            }
            broadcast = true;
            None
        } else {
            let index = target.parse::<usize>().map_err(|_| invalid_args())?;
            if index == 0
                || assignments
                    .iter()
                    .any(|item: &DisplayAssignment| item.display_index == Some(index))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "display indexes must be positive and unique",
                ));
            }
            Some(index)
        };
        assignments.push(DisplayAssignment {
            display_index,
            source: parse_source(source)?,
        });
    }
    if assignments.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "provide at least one display assignment",
        ));
    }
    Ok(assignments)
}

fn assignment_cli_map(assignments: &[DisplayAssignment]) -> String {
    assignments
        .iter()
        .map(|assignment| {
            format!(
                "{}={}",
                assignment
                    .display_index
                    .map_or_else(|| "all".to_owned(), |index| index.to_string()),
                assignment.source.cli_name()
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

trait MenuActions {
    fn displays(&mut self) -> io::Result<Vec<String>>;
    fn switch(&mut self, assignments: &[DisplayAssignment]) -> io::Result<String>;
    fn watch(&mut self, assignments: &[DisplayAssignment], dry_run: bool) -> io::Result<String>;
    fn register(&mut self, assignments: &[DisplayAssignment]) -> io::Result<String>;
    fn stop(&mut self) -> io::Result<String>;
    fn deregister(&mut self) -> io::Result<String>;
    fn status(&mut self) -> io::Result<String>;
    fn uninstall(&mut self) -> io::Result<String>;
}

fn run_interactive() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut actions = CliActions::new()?;
    run_menu(&mut input, &mut output, &mut actions)
}

fn run_menu<R: BufRead, W: Write, A: MenuActions>(
    input: &mut R,
    output: &mut W,
    actions: &mut A,
) -> io::Result<()> {
    loop {
        writeln!(output, "\nMonitor Switch")?;
        writeln!(output, "1) Choose displays and switch them now")?;
        writeln!(
            output,
            "2) Choose displays and watch the Logitech Bolt USB switch"
        )?;
        writeln!(output, "3) Register selected displays to switch at login")?;
        writeln!(output, "4) Stop watcher (keep startup registration)")?;
        writeln!(output, "5) Deregister startup watcher")?;
        writeln!(output, "6) Startup status")?;
        writeln!(output, "7) Uninstall completely")?;
        writeln!(output, "q) Quit")?;
        write!(output, "Choose an action: ")?;
        output.flush()?;
        let Some(choice) = read_choice(input)? else {
            return Ok(());
        };
        match choice.as_str() {
            "1" => {
                if let Some(assignments) = choose_mapping(input, output, actions)? {
                    show_action_result(output, actions.switch(&assignments))?;
                }
            }
            "2" => {
                if choose_trigger(input, output)? {
                    if let Some(assignments) = choose_mapping(input, output, actions)? {
                        writeln!(
                            output,
                            "Waiting for Logitech Bolt receiver USB attach; press Ctrl-C to stop."
                        )?;
                        show_action_result(output, actions.watch(&assignments, false))?;
                    }
                }
            }
            "3" => {
                if choose_trigger(input, output)? {
                    if let Some(assignments) = choose_mapping(input, output, actions)? {
                        show_action_result(output, actions.register(&assignments))?;
                    }
                }
            }
            "4" => show_action_result(output, actions.stop())?,
            "5" => show_action_result(output, actions.deregister())?,
            "6" => show_action_result(output, actions.status())?,
            "7" => {
                if confirm_uninstall(input, output)? {
                    show_action_result(output, actions.uninstall())?;
                    return Ok(());
                }
                writeln!(output, "Uninstall cancelled.")?;
            }
            "q" | "Q" => return Ok(()),
            _ => writeln!(output, "Choose one of the listed options.")?,
        }
    }
}

fn choose_trigger<R: BufRead, W: Write>(input: &mut R, output: &mut W) -> io::Result<bool> {
    loop {
        writeln!(output, "USB trigger:")?;
        writeln!(output, "1) Logitech Bolt receiver (USB ID 046d:c548)")?;
        writeln!(output, "q) Back")?;
        write!(output, "Choose a trigger: ")?;
        output.flush()?;
        match read_choice(input)?.as_deref() {
            Some("1") => return Ok(true),
            Some("q" | "Q") | None => return Ok(false),
            _ => writeln!(output, "Choose 1 or q.")?,
        }
    }
}

fn choose_mapping<R: BufRead, W: Write, A: MenuActions>(
    input: &mut R,
    output: &mut W,
    actions: &mut A,
) -> io::Result<Option<Vec<DisplayAssignment>>> {
    let displays = actions.displays()?;
    if displays.is_empty() {
        writeln!(
            output,
            "No connected external displays are available to configure."
        )?;
        return Ok(None);
    }
    writeln!(output, "Connected external displays:")?;
    for (index, display) in displays.iter().enumerate() {
        writeln!(output, "{}) {display}", index + 1)?;
    }
    let selected = loop {
        write!(
            output,
            "Choose display numbers to change (comma-separated, or 'a' for all; q to go back): "
        )?;
        output.flush()?;
        match read_choice(input)? {
            Some(answer) if answer.eq_ignore_ascii_case("q") => return Ok(None),
            Some(answer) => match parse_display_selection(&answer, displays.len()) {
                Ok(selected) => break selected,
                Err(message) => writeln!(output, "{message}")?,
            },
            None => return Ok(None),
        }
    };
    let mut mapping = Vec::with_capacity(selected.len());
    for index in selected {
        writeln!(output, "External display {index}: {}", displays[index - 1])?;
        let Some(source) = choose_source(input, output)? else {
            return Ok(None);
        };
        mapping.push(DisplayAssignment {
            display_index: Some(index),
            source,
        });
    }
    Ok(Some(mapping))
}

fn parse_display_selection(answer: &str, display_count: usize) -> Result<Vec<usize>, String> {
    if answer.eq_ignore_ascii_case("a") {
        return Ok((1..=display_count).collect());
    }
    let mut selected = Vec::new();
    for part in answer.split(',') {
        let index = part
            .trim()
            .parse::<usize>()
            .map_err(|_| "Enter display numbers separated by commas, or 'a'.".to_owned())?;
        if index == 0 || index > display_count {
            return Err(format!(
                "Display number must be between 1 and {display_count}."
            ));
        }
        if selected.contains(&index) {
            return Err(format!("Display {index} was selected more than once."));
        }
        selected.push(index);
    }
    if selected.is_empty() {
        return Err("Select at least one display.".to_owned());
    }
    Ok(selected)
}

fn choose_source<R: BufRead, W: Write>(
    input: &mut R,
    output: &mut W,
) -> io::Result<Option<InputSource>> {
    loop {
        writeln!(output, "Input to select on this display:")?;
        for (index, source) in InputSource::OPTIONS.iter().enumerate() {
            writeln!(output, "{}) {}", index + 1, source.name)?;
        }
        writeln!(output, "q) Back")?;
        write!(output, "Choose an input: ")?;
        output.flush()?;
        match read_choice(input)?.as_deref() {
            Some("1") => return Ok(Some(InputSource::OPTIONS[0])),
            Some("2") => return Ok(Some(InputSource::OPTIONS[1])),
            Some("3") => return Ok(Some(InputSource::OPTIONS[2])),
            Some("q" | "Q") | None => return Ok(None),
            _ => writeln!(output, "Choose 1, 2, 3, or q.")?,
        }
    }
}

fn confirm_uninstall<R: BufRead, W: Write>(input: &mut R, output: &mut W) -> io::Result<bool> {
    write!(
        output,
        "Remove the startup watcher and this executable? Type 'yes' to confirm: "
    )?;
    output.flush()?;
    Ok(read_choice(input)?.is_some_and(|answer| answer.eq_ignore_ascii_case("yes")))
}

fn read_choice<R: BufRead>(input: &mut R) -> io::Result<Option<String>> {
    let mut line = String::new();
    if input.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim().to_owned()))
}

fn show_action_result<W: Write>(output: &mut W, result: io::Result<String>) -> io::Result<()> {
    match result {
        Ok(message) => writeln!(output, "{message}"),
        Err(error) => writeln!(output, "error: {error}"),
    }
}

struct CliActions {
    startup: startup::StartupManager<startup::ProcessRunner>,
}

impl CliActions {
    fn new() -> io::Result<Self> {
        Ok(Self {
            startup: startup::default_manager()?,
        })
    }
}

impl MenuActions for CliActions {
    fn displays(&mut self) -> io::Result<Vec<String>> {
        list_platform_displays()
    }

    fn switch(&mut self, assignments: &[DisplayAssignment]) -> io::Result<String> {
        let count = switch_platform(assignments)?;
        let mapping = assignment_cli_map(assignments);
        let human_mapping = assignments
            .iter()
            .map(|assignment| {
                format!(
                    "display {} → {}",
                    assignment
                        .display_index
                        .map_or_else(|| "all".to_owned(), |index| index.to_string()),
                    assignment.source.name
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        Ok(format!(
            "Applied input mapping [{human_mapping}] to {count} external display endpoint(s) (mapping {mapping})."
        ))
    }

    fn watch(&mut self, assignments: &[DisplayAssignment], dry_run: bool) -> io::Result<String> {
        watch_platform(assignments, dry_run)?;
        Ok("Watcher stopped.".to_owned())
    }

    fn register(&mut self, assignments: &[DisplayAssignment]) -> io::Result<String> {
        self.startup.register(assignments)?;
        Ok("Registered the Logitech Bolt watcher to start at login.".to_owned())
    }

    fn stop(&mut self) -> io::Result<String> {
        self.startup.stop()?;
        Ok("Stopped the watcher. Startup registration is still enabled; it will start at the next login.".to_owned())
    }

    fn deregister(&mut self) -> io::Result<String> {
        self.startup.deregister()?;
        Ok("Stopped and deregistered the login watcher.".to_owned())
    }

    fn status(&mut self) -> io::Result<String> {
        self.startup.status()
    }

    fn uninstall(&mut self) -> io::Result<String> {
        let executable = env::current_exe()?;
        self.startup.uninstall(&executable)?;
        Ok(format!(
            "Removed startup registration and {}.",
            executable.display()
        ))
    }
}

#[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
fn switch_platform(assignments: &[DisplayAssignment]) -> io::Result<usize> {
    platform::switch_all(assignments)
}

#[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
fn switch_platform(_: &[DisplayAssignment]) -> io::Result<usize> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this macOS build supports Apple Silicon only",
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn switch_platform(_: &[DisplayAssignment]) -> io::Result<usize> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "supported platforms are Ubuntu/Linux and Apple Silicon macOS",
    ))
}

#[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
fn watch_platform(assignments: &[DisplayAssignment], dry_run: bool) -> io::Result<usize> {
    platform::watch_bolt_receiver(assignments.to_vec(), dry_run)
}

#[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
fn watch_platform(_: &[DisplayAssignment], _: bool) -> io::Result<usize> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this macOS build supports Apple Silicon only",
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn watch_platform(_: &[DisplayAssignment], _: bool) -> io::Result<usize> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "supported platforms are Ubuntu/Linux and Apple Silicon macOS",
    ))
}

#[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
fn list_platform_displays() -> io::Result<Vec<String>> {
    platform::display_labels()
}

#[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
fn list_platform_displays() -> io::Result<Vec<String>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this macOS build supports Apple Silicon only",
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn list_platform_displays() -> io::Result<Vec<String>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "supported platforms are Ubuntu/Linux and Apple Silicon macOS",
    ))
}

#[cfg(any(target_os = "linux", test))]
fn is_bolt_add_event(event: &[u8]) -> bool {
    let fields = event
        .split(|byte| *byte == 0)
        .filter_map(|field| std::str::from_utf8(field).ok());
    let mut action_add = false;
    let mut subsystem_usb = false;
    let mut device_type = false;
    let mut product_match = false;
    for field in fields {
        action_add |= field == "ACTION=add";
        subsystem_usb |= field == "SUBSYSTEM=usb";
        device_type |= field == "DEVTYPE=usb_device";
        if let Some(product) = field.strip_prefix("PRODUCT=") {
            let mut ids = product.split('/');
            product_match = ids.next().is_some_and(|id| id.eq_ignore_ascii_case("46d"))
                && ids.next().is_some_and(|id| id.eq_ignore_ascii_case("c548"));
        }
    }
    action_add && subsystem_usb && device_type && product_match
}

struct DisplayTarget<T> {
    id: T,
    index: usize,
    external: bool,
    connected: bool,
}

fn send_input_to_targets<T>(
    targets: &[DisplayTarget<T>],
    assignments: &[DisplayAssignment],
    mut send: impl FnMut(&T, u8, u8) -> io::Result<()>,
) -> io::Result<usize> {
    if assignments.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "select at least one display to change",
        ));
    }
    let selected = targets
        .iter()
        .filter(|target| target.external && target.connected)
        .collect::<Vec<_>>();
    if selected.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no connected external displays were available",
        ));
    }
    let assigned = if assignments.len() == 1 && assignments[0].display_index.is_none() {
        selected
            .iter()
            .map(|target| (*target, assignments[0].source))
            .collect::<Vec<_>>()
    } else {
        let mut assigned: Vec<(&DisplayTarget<T>, InputSource)> =
            Vec::with_capacity(assignments.len());
        for assignment in assignments {
            let Some(index) = assignment.display_index else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a broadcast input cannot be combined with display-specific assignments",
                ));
            };
            let Some(target) = selected.iter().find(|target| target.index == index) else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("configured external display {index} is not connected; no displays were changed"),
                ));
            };
            if assigned.iter().any(|(existing, _)| existing.index == index) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("external display {index} was selected more than once"),
                ));
            }
            assigned.push((*target, assignment.source));
        }
        assigned
    };
    let mut considered = 0usize;
    let mut sent = 0usize;
    let mut failures = Vec::new();
    for (target, source) in assigned {
        considered += 1;
        match send(&target.id, INPUT_SOURCE_VCP, source.code) {
            Ok(()) => sent += 1,
            Err(error) => failures.push(error.to_string()),
        }
    }
    if considered == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no connected external displays were available",
        ));
    }
    if !failures.is_empty() {
        return Err(io::Error::other(format!(
            "sent to {sent} of {considered} connected external display(s); {} write(s) failed: {}",
            failures.len(),
            failures.join("; ")
        )));
    }
    Ok(sent)
}

mod startup {
    use super::*;
    use std::{
        ffi::{OsStr, OsString},
        fs,
        path::{Path, PathBuf},
        process::Command,
    };

    const SYSTEMD_UNIT: &str = "monitor-switch.service";
    const LAUNCH_AGENT: &str = "com.appunni.monitor-switch";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Platform {
        #[allow(dead_code)]
        Linux,
        #[allow(dead_code)]
        MacOs,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub struct CommandResult {
        pub success: bool,
        pub stdout: String,
        pub stderr: String,
    }

    pub trait CommandRunner {
        fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<CommandResult>;
    }

    pub struct ProcessRunner;

    impl CommandRunner for ProcessRunner {
        fn run(&mut self, program: &str, args: &[OsString]) -> io::Result<CommandResult> {
            let output = Command::new(program).args(args).output()?;
            Ok(CommandResult {
                success: output.status.success(),
                stdout: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            })
        }
    }

    pub struct StartupManager<R: CommandRunner> {
        platform: Platform,
        config_path: PathBuf,
        executable_path: PathBuf,
        runner: R,
    }

    impl<R: CommandRunner> StartupManager<R> {
        pub fn new(
            platform: Platform,
            config_path: PathBuf,
            executable_path: PathBuf,
            runner: R,
        ) -> Self {
            Self {
                platform,
                config_path,
                executable_path,
                runner,
            }
        }

        pub fn register(&mut self, assignments: &[DisplayAssignment]) -> io::Result<()> {
            let contents = match self.platform {
                Platform::Linux => systemd_unit(&self.executable_path, assignments),
                Platform::MacOs => launch_agent(&self.executable_path, assignments),
            };
            if let Some(parent) = self.config_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&self.config_path, contents)?;
            match self.platform {
                Platform::Linux => {
                    self.checked("systemctl", &args(["--user", "daemon-reload"]))?;
                    self.checked(
                        "systemctl",
                        &args(["--user", "enable", "--now", SYSTEMD_UNIT]),
                    )?;
                }
                Platform::MacOs => {
                    let target = self.gui_target()?;
                    let _ = self.runner.run(
                        "launchctl",
                        &args_os([
                            OsStr::new("bootout"),
                            target.as_os_str(),
                            self.config_path.as_os_str(),
                        ]),
                    );
                    self.checked(
                        "launchctl",
                        &args_os([
                            OsStr::new("bootstrap"),
                            target.as_os_str(),
                            self.config_path.as_os_str(),
                        ]),
                    )?;
                }
            }
            Ok(())
        }

        pub fn stop(&mut self) -> io::Result<()> {
            if !self.config_path.exists() {
                return Ok(());
            }
            match self.platform {
                Platform::Linux => {
                    self.checked("systemctl", &args(["--user", "stop", SYSTEMD_UNIT]))?;
                }
                Platform::MacOs => {
                    let target = self.gui_target()?;
                    let result = self.runner.run(
                        "launchctl",
                        &args_os([
                            OsStr::new("print"),
                            OsStr::new(&format!("{}/{}", target.to_string_lossy(), LAUNCH_AGENT)),
                        ]),
                    )?;
                    if result.success {
                        self.checked(
                            "launchctl",
                            &args_os([
                                OsStr::new("bootout"),
                                target.as_os_str(),
                                self.config_path.as_os_str(),
                            ]),
                        )?;
                    }
                }
            }
            Ok(())
        }

        pub fn deregister(&mut self) -> io::Result<()> {
            if !self.config_path.exists() {
                return Ok(());
            }
            match self.platform {
                Platform::Linux => {
                    self.checked(
                        "systemctl",
                        &args(["--user", "disable", "--now", SYSTEMD_UNIT]),
                    )?;
                    fs::remove_file(&self.config_path)?;
                    self.checked("systemctl", &args(["--user", "daemon-reload"]))?;
                }
                Platform::MacOs => {
                    let target = self.gui_target()?;
                    let result = self.runner.run(
                        "launchctl",
                        &args_os([
                            OsStr::new("print"),
                            OsStr::new(&format!("{}/{}", target.to_string_lossy(), LAUNCH_AGENT)),
                        ]),
                    )?;
                    if result.success {
                        self.checked(
                            "launchctl",
                            &args_os([
                                OsStr::new("bootout"),
                                target.as_os_str(),
                                self.config_path.as_os_str(),
                            ]),
                        )?;
                    }
                    fs::remove_file(&self.config_path)?;
                }
            }
            Ok(())
        }

        pub fn status(&mut self) -> io::Result<String> {
            if !self.config_path.exists() {
                return Ok("No startup watcher is registered.".to_owned());
            }
            let active = match self.platform {
                Platform::Linux => {
                    self.runner
                        .run("systemctl", &args(["--user", "is-active", SYSTEMD_UNIT]))?
                        .success
                }
                Platform::MacOs => {
                    let target = self.gui_target()?;
                    self.runner
                        .run(
                            "launchctl",
                            &args_os([
                                OsStr::new("print"),
                                OsStr::new(&format!(
                                    "{}/{}",
                                    target.to_string_lossy(),
                                    LAUNCH_AGENT
                                )),
                            ]),
                        )?
                        .success
                }
            };
            Ok(if active {
                "Startup watcher is registered and running.".to_owned()
            } else {
                "Startup watcher is registered but stopped.".to_owned()
            })
        }

        pub fn uninstall(&mut self, executable: &Path) -> io::Result<()> {
            self.deregister()?;
            match fs::remove_file(executable) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            }
        }

        fn checked(&mut self, program: &str, args: &[OsString]) -> io::Result<()> {
            let result = self.runner.run(program, args)?;
            if result.success {
                Ok(())
            } else {
                Err(io::Error::other(format!(
                    "{program} failed: {}",
                    if result.stderr.is_empty() {
                        result.stdout
                    } else {
                        result.stderr
                    }
                )))
            }
        }

        fn gui_target(&mut self) -> io::Result<OsString> {
            let result = self.runner.run("id", &[OsString::from("-u")])?;
            if !result.success || result.stdout.is_empty() {
                return Err(io::Error::other("could not determine the macOS user id"));
            }
            Ok(OsString::from(format!("gui/{}", result.stdout)))
        }
    }

    pub fn default_manager() -> io::Result<StartupManager<ProcessRunner>> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("HOME is not set"))?;
        let executable = env::current_exe()?;
        #[cfg(target_os = "linux")]
        let (platform, config) = (
            Platform::Linux,
            home.join(".config/systemd/user").join(SYSTEMD_UNIT),
        );
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let (platform, config) = (
            Platform::MacOs,
            home.join("Library/LaunchAgents")
                .join(format!("{LAUNCH_AGENT}.plist")),
        );
        #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
        let (platform, config) = (
            Platform::MacOs,
            home.join("Library/LaunchAgents")
                .join(format!("{LAUNCH_AGENT}.plist")),
        );
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "startup registration supports Linux and macOS only",
        ));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        Ok(StartupManager::new(
            platform,
            config,
            executable,
            ProcessRunner,
        ))
    }

    pub fn systemd_unit(executable: &Path, assignments: &[DisplayAssignment]) -> String {
        format!(
            "[Unit]\nDescription=Switch external monitor inputs when the Logitech Bolt receiver attaches\n\n[Service]\nExecStart={} watch {}\nRestart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n",
            systemd_quote(&executable.to_string_lossy()),
            assignment_cli_map(assignments)
        )
    }

    pub fn launch_agent(executable: &Path, assignments: &[DisplayAssignment]) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>{LAUNCH_AGENT}</string>\n  <key>ProgramArguments</key><array><string>{}</string><string>watch</string><string>{}</string></array>\n  <key>RunAtLoad</key><true/>\n  <key>KeepAlive</key><true/>\n</dict>\n</plist>\n",
            xml_escape(&executable.to_string_lossy()),
            assignment_cli_map(assignments)
        )
    }

    fn systemd_quote(value: &str) -> String {
        format!(
            "\"{}\"",
            value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('%', "%%")
        )
    }

    fn xml_escape(value: &str) -> String {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    fn args<const N: usize>(values: [&str; N]) -> Vec<OsString> {
        values.into_iter().map(OsString::from).collect()
    }

    fn args_os<const N: usize>(values: [&OsStr; N]) -> Vec<OsString> {
        values.into_iter().map(OsStr::to_os_string).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        fs,
        path::PathBuf,
        rc::Rc,
        sync::atomic::{AtomicU64, Ordering},
    };

    static TEMP_ID: AtomicU64 = AtomicU64::new(0);

    fn test_dir(name: &str) -> PathBuf {
        let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            env::temp_dir().join(format!("monitor-switch-test-{}-{name}-{id}", process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn parses_only_supported_input_names() {
        assert_eq!(InputSource::parse("USB-C").unwrap().code, 0x1b);
        assert_eq!(InputSource::parse("hdmi1").unwrap().code, 0x11);
        assert_eq!(InputSource::parse("HDMI2").unwrap().code, 0x12);
        assert!(InputSource::parse("0x11").is_err());
        assert!(InputSource::parse("displayport").is_err());
        assert_eq!(
            assignment_cli_map(&parse_assignments("2=hdmi1,1=usb-c").unwrap()),
            "2=hdmi1,1=usb-c"
        );
        assert_eq!(
            assignment_cli_map(&parse_assignments("all=usb-c").unwrap()),
            "all=usb-c"
        );
        assert!(parse_assignments("usb-c").is_err());
        assert!(parse_assignments("1=hdmi1,1=usb-c").is_err());
        assert!(parse_assignments("0=hdmi1").is_err());
        assert!(parse_assignments("1=hdmi1,all=usb-c").is_err());
        assert!(parse_assignments("all=usb-c,1=hdmi1").is_err());
    }

    #[test]
    fn display_selection_accepts_subsets_and_rejects_invalid_numbers() {
        assert_eq!(parse_display_selection("2", 2).unwrap(), [2]);
        assert_eq!(parse_display_selection("2,1", 2).unwrap(), [2, 1]);
        assert_eq!(parse_display_selection("a", 2).unwrap(), [1, 2]);
        assert!(parse_display_selection("0", 2).is_err());
        assert!(parse_display_selection("3", 2).is_err());
        assert!(parse_display_selection("1,1", 2).is_err());
    }

    #[derive(Default)]
    struct MockDisplayWriter {
        writes: Vec<(String, u8, u8)>,
    }

    #[test]
    fn mock_switch_sends_only_vcp_input_to_connected_external_displays() {
        let targets = [
            DisplayTarget {
                id: "external-1".to_owned(),
                index: 1,
                external: true,
                connected: true,
            },
            DisplayTarget {
                id: "external-disconnected".to_owned(),
                index: 3,
                external: true,
                connected: false,
            },
            DisplayTarget {
                id: "internal-panel".to_owned(),
                index: 0,
                external: false,
                connected: true,
            },
            DisplayTarget {
                id: "external-2".to_owned(),
                index: 2,
                external: true,
                connected: true,
            },
        ];
        let mut mock = MockDisplayWriter::default();
        let sent = send_input_to_targets(
            &targets,
            &[DisplayAssignment {
                display_index: None,
                source: InputSource::OPTIONS[1],
            }],
            |id, feature, value| {
                mock.writes.push((id.clone(), feature, value));
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(sent, 2);
        assert_eq!(
            mock.writes,
            vec![
                ("external-1".to_owned(), 0x60, 0x11),
                ("external-2".to_owned(), 0x60, 0x11)
            ]
        );
    }

    #[test]
    fn mock_switch_reports_empty_targets_and_partial_failures() {
        let empty: [DisplayTarget<&str>; 0] = [];
        assert_eq!(
            send_input_to_targets(
                &empty,
                &[DisplayAssignment {
                    display_index: None,
                    source: InputSource::OPTIONS[0],
                }],
                |_, _, _| Ok(()),
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::NotFound
        );
        let targets = [
            DisplayTarget {
                id: "ok",
                index: 1,
                external: true,
                connected: true,
            },
            DisplayTarget {
                id: "failed",
                index: 2,
                external: true,
                connected: true,
            },
        ];
        let error = send_input_to_targets(
            &targets,
            &[DisplayAssignment {
                display_index: None,
                source: InputSource::OPTIONS[2],
            }],
            |id, _, _| {
                if *id == "failed" {
                    Err(io::Error::other("mock DDC failure"))
                } else {
                    Ok(())
                }
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("sent to 1 of 2"));
        assert!(error.to_string().contains("mock DDC failure"));
    }

    #[test]
    fn mock_switch_maps_a_distinct_input_to_each_monitor_and_refuses_count_mismatch() {
        let targets = [
            DisplayTarget {
                id: "Dell left",
                index: 1,
                external: true,
                connected: true,
            },
            DisplayTarget {
                id: "built-in panel",
                index: 0,
                external: false,
                connected: true,
            },
            DisplayTarget {
                id: "Dell right",
                index: 2,
                external: true,
                connected: true,
            },
        ];
        let mut writes = Vec::new();
        assert_eq!(
            send_input_to_targets(
                &targets,
                &[
                    DisplayAssignment {
                        display_index: Some(1),
                        source: InputSource::OPTIONS[0],
                    },
                    DisplayAssignment {
                        display_index: Some(2),
                        source: InputSource::OPTIONS[2],
                    },
                ],
                |id, feature, value| {
                    writes.push((*id, feature, value));
                    Ok(())
                },
            )
            .unwrap(),
            2
        );
        assert_eq!(
            writes,
            [("Dell left", 0x60, 0x1b), ("Dell right", 0x60, 0x12)]
        );

        writes.clear();
        let error = send_input_to_targets(
            &targets,
            &[DisplayAssignment {
                display_index: Some(3),
                source: InputSource::OPTIONS[1],
            }],
            |id, feature, value| {
                writes.push((*id, feature, value));
                Ok(())
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("display 3 is not connected"));
        assert!(
            writes.is_empty(),
            "validate the whole mapping before any write"
        );
    }

    #[test]
    fn mock_switch_changes_only_the_selected_display() {
        let targets = [
            DisplayTarget {
                id: "Dell left",
                index: 1,
                external: true,
                connected: true,
            },
            DisplayTarget {
                id: "Dell right",
                index: 2,
                external: true,
                connected: true,
            },
        ];
        let mut writes = Vec::new();
        assert_eq!(
            send_input_to_targets(
                &targets,
                &[DisplayAssignment {
                    display_index: Some(2),
                    source: InputSource::OPTIONS[1],
                }],
                |id, feature, value| {
                    writes.push((*id, feature, value));
                    Ok(())
                },
            )
            .unwrap(),
            1
        );
        assert_eq!(writes, [("Dell right", 0x60, 0x11)]);
    }

    #[test]
    fn bolt_event_filter_matches_only_receiver_attach() {
        let bolt_add = b"ACTION=add\0SUBSYSTEM=usb\0DEVTYPE=usb_device\0PRODUCT=46d/c548/1200\0";
        let bolt_remove =
            b"ACTION=remove\0SUBSYSTEM=usb\0DEVTYPE=usb_device\0PRODUCT=46d/c548/1200\0";
        let other_device =
            b"ACTION=add\0SUBSYSTEM=usb\0DEVTYPE=usb_device\0PRODUCT=46d/08e5/1200\0";
        let usb_interface =
            b"ACTION=add\0SUBSYSTEM=usb\0DEVTYPE=usb_interface\0PRODUCT=46d/c548/1200\0";
        assert!(is_bolt_add_event(bolt_add));
        assert!(!is_bolt_add_event(bolt_remove));
        assert!(!is_bolt_add_event(other_device));
        assert!(!is_bolt_add_event(usb_interface));
    }

    #[derive(Default)]
    struct MockActions {
        calls: Vec<String>,
    }

    impl MenuActions for MockActions {
        fn displays(&mut self) -> io::Result<Vec<String>> {
            Ok(vec![
                "Dell S2725QC (mock display 1)".to_owned(),
                "Dell S2725QC (mock display 2)".to_owned(),
            ])
        }
        fn switch(&mut self, assignments: &[DisplayAssignment]) -> io::Result<String> {
            self.calls
                .push(format!("switch:{}", assignment_cli_map(assignments)));
            Ok("mock switch complete".to_owned())
        }
        fn watch(
            &mut self,
            assignments: &[DisplayAssignment],
            dry_run: bool,
        ) -> io::Result<String> {
            self.calls.push(format!(
                "watch:{}:dry={dry_run}",
                assignment_cli_map(assignments)
            ));
            Ok("mock watcher stopped".to_owned())
        }
        fn register(&mut self, assignments: &[DisplayAssignment]) -> io::Result<String> {
            self.calls
                .push(format!("register:{}", assignment_cli_map(assignments)));
            Ok("mock startup registered".to_owned())
        }
        fn stop(&mut self) -> io::Result<String> {
            self.calls.push("stop".to_owned());
            Ok("mock watcher stopped".to_owned())
        }
        fn deregister(&mut self) -> io::Result<String> {
            self.calls.push("deregister".to_owned());
            Ok("mock startup removed".to_owned())
        }
        fn status(&mut self) -> io::Result<String> {
            self.calls.push("status".to_owned());
            Ok("mock status".to_owned())
        }
        fn uninstall(&mut self) -> io::Result<String> {
            self.calls.push("uninstall".to_owned());
            Ok("mock files removed".to_owned())
        }
    }

    #[test]
    fn interactive_menu_selects_target_trigger_and_input() {
        let mut actions = MockActions::default();
        let mut input = io::Cursor::new("1\n1,2\n2\n3\n2\n1\n2\n1\n3\n1\n1,2\n1\n1\nq\n");
        let mut output = Vec::new();
        run_menu(&mut input, &mut output, &mut actions).unwrap();
        assert_eq!(
            actions.calls,
            [
                "switch:1=hdmi1,2=hdmi2",
                "watch:2=usb-c:dry=false",
                "register:1=usb-c,2=usb-c"
            ]
        );
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("Logitech Bolt receiver (USB ID 046d:c548)"));
        assert!(output.contains("Connected external displays:"));
        assert!(output.contains("USB-C"));
        assert!(output.contains("HDMI 1"));
        assert!(output.contains("HDMI 2"));
        assert!(output.contains("Dell S2725QC (mock display 2)"));
    }

    #[test]
    fn interactive_menu_confirms_uninstall_and_exposes_stop_deregister_status() {
        let mut actions = MockActions::default();
        let mut input = io::Cursor::new("4\n5\n6\n7\nno\n7\nyes\n");
        let mut output = Vec::new();
        run_menu(&mut input, &mut output, &mut actions).unwrap();
        assert_eq!(actions.calls, ["stop", "deregister", "status", "uninstall"]);
        assert!(String::from_utf8(output)
            .unwrap()
            .contains("Uninstall cancelled."));
    }

    #[derive(Default)]
    struct MockRunner {
        calls: Rc<RefCell<Vec<(String, Vec<String>)>>>,
        succeeds: bool,
    }

    impl startup::CommandRunner for MockRunner {
        fn run(
            &mut self,
            program: &str,
            args: &[std::ffi::OsString],
        ) -> io::Result<startup::CommandResult> {
            self.calls.borrow_mut().push((
                program.to_owned(),
                args.iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect(),
            ));
            Ok(startup::CommandResult {
                success: self.succeeds,
                stdout: if self.succeeds {
                    "active".to_owned()
                } else {
                    String::new()
                },
                stderr: if self.succeeds {
                    String::new()
                } else {
                    "mock failure".to_owned()
                },
            })
        }
    }

    #[test]
    fn startup_register_stop_deregister_and_uninstall_are_clean_with_mock_commands() {
        let root = test_dir("lifecycle");
        let config = root.join("systemd/monitor-switch.service");
        let executable = root.join("bin/monitor-switch");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, "mock executable").unwrap();
        let command_calls = Rc::new(RefCell::new(Vec::new()));
        let runner = MockRunner {
            calls: command_calls.clone(),
            succeeds: true,
        };
        let mut manager = startup::StartupManager::new(
            startup::Platform::Linux,
            config.clone(),
            executable.clone(),
            runner,
        );

        manager
            .register(&[
                DisplayAssignment {
                    display_index: Some(1),
                    source: InputSource::OPTIONS[0],
                },
                DisplayAssignment {
                    display_index: Some(2),
                    source: InputSource::OPTIONS[1],
                },
            ])
            .unwrap();
        let unit = fs::read_to_string(&config).unwrap();
        assert!(unit.contains("ExecStart=\""));
        assert!(unit.contains("watch 1=usb-c,2=hdmi1"));
        assert!(unit.contains("Restart=on-failure"));
        assert!(manager.status().unwrap().contains("registered and running"));
        manager.stop().unwrap();
        assert!(config.exists(), "stop must keep login registration");
        manager.deregister().unwrap();
        assert!(!config.exists(), "deregister must remove the startup file");

        // Re-register, then exercise the same cleanup used by explicit uninstall.
        manager
            .register(&[
                DisplayAssignment {
                    display_index: Some(1),
                    source: InputSource::OPTIONS[1],
                },
                DisplayAssignment {
                    display_index: Some(2),
                    source: InputSource::OPTIONS[2],
                },
            ])
            .unwrap();
        manager.uninstall(&executable).unwrap();
        assert!(!config.exists());
        assert!(!executable.exists());

        let calls = command_calls.borrow();
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl"
                && args.iter().map(String::as_str).collect::<Vec<_>>()
                    == ["--user", "enable", "--now", "monitor-switch.service"]
        }));
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl"
                && args.iter().map(String::as_str).collect::<Vec<_>>()
                    == ["--user", "stop", "monitor-switch.service"]
        }));
        assert!(calls.iter().any(|(program, args)| {
            program == "systemctl"
                && args.iter().map(String::as_str).collect::<Vec<_>>()
                    == ["--user", "disable", "--now", "monitor-switch.service"]
        }));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn startup_files_escape_paths_and_include_platform_commands() {
        let path = PathBuf::from("/tmp/monitor & switch/bin/monitor-switch");
        let plist = startup::launch_agent(
            &path,
            &[
                DisplayAssignment {
                    display_index: Some(1),
                    source: InputSource::OPTIONS[0],
                },
                DisplayAssignment {
                    display_index: Some(2),
                    source: InputSource::OPTIONS[1],
                },
            ],
        );
        assert!(plist.contains("/tmp/monitor &amp; switch/bin/monitor-switch"));
        assert!(plist.contains("<string>watch</string><string>1=usb-c,2=hdmi1</string>"));
        assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        let unit = startup::systemd_unit(
            &PathBuf::from("/tmp/100% \"switch\""),
            &[DisplayAssignment {
                display_index: None,
                source: InputSource::OPTIONS[1],
            }],
        );
        assert!(unit.contains("100%% \\\"switch\\\""));
        assert!(unit.contains("watch all=hdmi1"));
    }

    #[test]
    fn macos_startup_lifecycle_uses_a_mock_launch_agent_runner() {
        let root = test_dir("launch-agent");
        let config = root.join("LaunchAgents/com.appunni.monitor-switch.plist");
        let executable = root.join("bin/monitor-switch");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, "mock executable").unwrap();
        let command_calls = Rc::new(RefCell::new(Vec::new()));
        let runner = MockRunner {
            calls: command_calls.clone(),
            succeeds: true,
        };
        let mut manager = startup::StartupManager::new(
            startup::Platform::MacOs,
            config.clone(),
            executable.clone(),
            runner,
        );
        manager
            .register(&[DisplayAssignment {
                display_index: Some(2),
                source: InputSource::OPTIONS[0],
            }])
            .unwrap();
        let plist = fs::read_to_string(&config).unwrap();
        assert!(plist.contains("<string>watch</string><string>2=usb-c</string>"));
        assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        assert!(manager.status().unwrap().contains("registered and running"));
        manager.stop().unwrap();
        assert!(
            config.exists(),
            "stop must keep the LaunchAgent registration"
        );
        manager.deregister().unwrap();
        assert!(
            !config.exists(),
            "deregister must remove the LaunchAgent file"
        );

        let calls = command_calls.borrow();
        assert!(calls.iter().any(|(program, args)| {
            program == "launchctl"
                && args.first().map(String::as_str) == Some("bootstrap")
                && args.get(1).map(String::as_str) == Some("gui/active")
        }));
        assert!(calls.iter().any(|(program, args)| {
            program == "launchctl"
                && args.first().map(String::as_str) == Some("bootout")
                && args.get(1).map(String::as_str) == Some("gui/active")
        }));
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::{
        collections::{BTreeMap, BTreeSet},
        ffi::{c_int, c_ulong, c_void},
        fs::{self, File, OpenOptions},
        os::fd::{AsRawFd, FromRawFd},
        path::PathBuf,
        thread,
        time::{Duration, Instant},
    };

    const I2C_RDWR: c_ulong = 0x0707;
    const I2C_M_RD: u16 = 0x0001;
    const DDC_I2C_ADDRESS: u16 = 0x37;
    const EDID_I2C_ADDRESS: u16 = 0x50;
    const EDID_LENGTH: usize = 128;
    const EDID_HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
    const LOGITECH_VENDOR_ID: &str = "046d";
    const LOGITECH_BOLT_RECEIVER_PRODUCT_ID: &str = "c548";
    const AF_NETLINK: c_int = 16;
    const SOCK_DGRAM: c_int = 2;
    const SOCK_CLOEXEC: c_int = 0x8_0000;
    const NETLINK_KOBJECT_UEVENT: c_int = 15;

    #[repr(C)]
    struct SockAddrNl {
        family: u16,
        pad: u16,
        pid: u32,
        groups: u32,
    }

    #[repr(C)]
    struct I2cMessage {
        address: u16,
        flags: u16,
        length: u16,
        buffer: *mut u8,
    }

    #[repr(C)]
    struct I2cTransfer {
        messages: *mut I2cMessage,
        count: u32,
    }

    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        fn socket(domain: c_int, socket_type: c_int, protocol: c_int) -> c_int;
        fn bind(fd: c_int, address: *const c_void, address_length: u32) -> c_int;
        fn recv(fd: c_int, buffer: *mut c_void, length: usize, flags: c_int) -> isize;
    }

    pub(super) fn watch_bolt_receiver(
        assignments: Vec<DisplayAssignment>,
        dry_run: bool,
    ) -> io::Result<usize> {
        // SAFETY: the arguments select a datagram netlink socket; a successful result is an owned fd.
        let descriptor = unsafe {
            socket(
                AF_NETLINK,
                SOCK_DGRAM | SOCK_CLOEXEC,
                NETLINK_KOBJECT_UEVENT,
            )
        };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `socket` returned a new owned file descriptor.
        let socket_file = unsafe { File::from_raw_fd(descriptor) };
        let address = SockAddrNl {
            family: AF_NETLINK as u16,
            pad: 0,
            pid: 0,
            groups: 1,
        };
        // SAFETY: the address is a live C-layout sockaddr_nl of the correct size.
        let bound = unsafe {
            bind(
                socket_file.as_raw_fd(),
                &address as *const SockAddrNl as *const c_void,
                std::mem::size_of::<SockAddrNl>() as u32,
            )
        };
        if bound < 0 {
            return Err(io::Error::last_os_error());
        }

        println!("watching USB hotplug events for Logitech Bolt receiver 046d:c548");
        let mut last_trigger = None;
        if bolt_receiver_is_present()? {
            trigger_switch(&assignments, dry_run);
            last_trigger = Some(Instant::now());
        }

        let mut event = [0u8; 8192];
        loop {
            // SAFETY: `event` is writable for the supplied length and the socket remains open.
            let received = unsafe {
                recv(
                    socket_file.as_raw_fd(),
                    event.as_mut_ptr() as *mut c_void,
                    event.len(),
                    0,
                )
            };
            if received < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if !super::is_bolt_add_event(&event[..received as usize]) {
                continue;
            }
            if last_trigger.is_some_and(|last: Instant| last.elapsed() < Duration::from_secs(2)) {
                continue;
            }

            trigger_switch(&assignments, dry_run);
            last_trigger = Some(Instant::now());
        }
    }

    fn bolt_receiver_is_present() -> io::Result<bool> {
        for entry in fs::read_dir("/sys/bus/usb/devices")? {
            let path = entry?.path();
            let vendor = fs::read_to_string(path.join("idVendor"));
            let product = fs::read_to_string(path.join("idProduct"));
            if vendor.is_ok_and(|id| id.trim().eq_ignore_ascii_case(LOGITECH_VENDOR_ID))
                && product.is_ok_and(|id| {
                    id.trim()
                        .eq_ignore_ascii_case(LOGITECH_BOLT_RECEIVER_PRODUCT_ID)
                })
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn trigger_switch(assignments: &[DisplayAssignment], dry_run: bool) {
        thread::sleep(Duration::from_millis(600));
        if dry_run {
            println!("dry-run: Bolt receiver attach detected; no monitor command sent");
            return;
        }
        match switch_all(assignments) {
            Ok(count) => println!(
                "receiver attach: applied the configured per-display input mapping to {count} endpoint(s)"
            ),
            Err(error) => eprintln!("receiver attach: {error}"),
        }
    }

    pub(super) fn switch_all(assignments: &[DisplayAssignment]) -> io::Result<usize> {
        let adapters = external_display_adapters()?;
        if adapters.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no connected external DRM display with an exposed DDC adapter was found",
            ));
        }

        let mut permission_failures = 0usize;
        let mut targets = Vec::new();

        for (index, (bus, _connectors)) in adapters.into_iter().enumerate() {
            let path = PathBuf::from(format!("/dev/i2c-{bus}"));
            let file = match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(file) => file,
                Err(error) => {
                    if error.kind() == io::ErrorKind::PermissionDenied {
                        permission_failures += 1;
                    }
                    continue;
                }
            };

            match read_monitor_edid(&file) {
                Ok(Some(_)) => targets.push(DisplayTarget {
                    id: (path, file),
                    index: index + 1,
                    external: true,
                    connected: true,
                }),
                Ok(None) | Err(_) => continue,
            }
        }

        if targets.is_empty() {
            let detail = if permission_failures > 0 {
                "No accessible external display EDID was found. Check the i2c-dev module and /dev/i2c-* permissions."
            } else {
                "No external display EDID was found on its DRM-mapped I2C adapter. Check the connection and DDC support."
            };
            return Err(io::Error::new(io::ErrorKind::NotFound, detail));
        }
        send_input_to_targets(&targets, assignments, |(path, file), feature, value| {
            write_input_source(file, feature, value)
                .map_err(|error| io::Error::other(format!("{}: {error}", path.display())))?;
            println!("sent input value 0x{value:02x} via {}", path.display());
            thread::sleep(Duration::from_millis(40));
            Ok(())
        })
    }

    fn external_display_adapters() -> io::Result<Vec<(u32, Vec<String>)>> {
        let mut buses: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
        for entry in fs::read_dir("/sys/class/drm")? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some((card, connector)) = name.split_once('-') else {
                continue;
            };
            if !card.strip_prefix("card").is_some_and(|index| {
                !index.is_empty() && index.chars().all(|character| character.is_ascii_digit())
            }) || !is_external_connector(connector)
            {
                continue;
            }

            let connector_path = entry.path();
            let connected = fs::read_to_string(connector_path.join("status"))
                .is_ok_and(|status| status.trim() == "connected");
            if !connected {
                continue;
            }

            let Ok(ddc_path) = fs::canonicalize(connector_path.join("ddc")) else {
                continue;
            };
            let Some(number) = ddc_path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("i2c-"))
                .and_then(|number| number.parse::<u32>().ok())
            else {
                continue;
            };
            buses
                .entry(number)
                .or_default()
                .insert(connector.to_owned());
        }
        Ok(buses
            .into_iter()
            .map(|(bus, connectors)| (bus, connectors.into_iter().collect()))
            .collect())
    }

    pub(super) fn display_labels() -> io::Result<Vec<String>> {
        let mut labels = Vec::new();
        for (bus, connectors) in external_display_adapters()? {
            let path = PathBuf::from(format!("/dev/i2c-{bus}"));
            let label = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .ok()
                .and_then(|file| read_monitor_edid(&file).ok().flatten())
                .and_then(|edid| edid_display_name(&edid));
            let connector_label = connectors.join(", ");
            labels.push(match label {
                Some(name) => format!("{name} ({connector_label}, DDC i2c-{bus})"),
                None => format!("External display ({connector_label}, DDC i2c-{bus})"),
            });
        }
        Ok(labels)
    }

    fn edid_display_name(edid: &[u8; EDID_LENGTH]) -> Option<String> {
        let mut name = None;
        for descriptor in [54usize, 72, 90, 108] {
            if edid[descriptor..descriptor + 5] == [0, 0, 0, 0xfc, 0] {
                let candidate = edid[descriptor + 5..descriptor + 18]
                    .iter()
                    .copied()
                    .take_while(|byte| *byte != 0 && *byte != b'\n')
                    .filter(|byte| byte.is_ascii_graphic() || *byte == b' ')
                    .map(char::from)
                    .collect::<String>()
                    .trim()
                    .to_owned();
                if !candidate.is_empty() {
                    name = Some(candidate);
                    break;
                }
            }
        }
        let name = name?;
        let serial = u32::from_le_bytes(edid[12..16].try_into().ok()?);
        if serial == 0 {
            Some(name)
        } else {
            Some(format!("{name}, S/N {serial}"))
        }
    }

    #[cfg(test)]
    mod platform_tests {
        use super::*;

        #[test]
        fn edid_label_includes_model_and_nonzero_serial() {
            let mut edid = [0; EDID_LENGTH];
            edid[12..16].copy_from_slice(&12345u32.to_le_bytes());
            edid[54..59].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
            edid[59..72].copy_from_slice(b"DELL S2725QC\n");

            assert_eq!(
                edid_display_name(&edid).as_deref(),
                Some("DELL S2725QC, S/N 12345")
            );
        }
    }

    fn is_external_connector(name: &str) -> bool {
        [
            "DP-",
            "HDMI-A-",
            "HDMI-B-",
            "DVI-I-",
            "DVI-D-",
            "DVI-A-",
            "VGA-",
            "USB-",
            "Composite-",
            "SVIDEO-",
            "Component-",
            "9PinDIN-",
            "TV-",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    }

    fn read_monitor_edid(file: &File) -> io::Result<Option<[u8; EDID_LENGTH]>> {
        let mut offset = [0u8];
        let mut edid = [0u8; EDID_LENGTH];
        let mut messages = [
            I2cMessage {
                address: EDID_I2C_ADDRESS,
                flags: 0,
                length: 1,
                buffer: offset.as_mut_ptr(),
            },
            I2cMessage {
                address: EDID_I2C_ADDRESS,
                flags: I2C_M_RD,
                length: EDID_LENGTH as u16,
                buffer: edid.as_mut_ptr(),
            },
        ];

        i2c_transfer(file, &mut messages)?;

        if edid[..EDID_HEADER.len()] != EDID_HEADER {
            return Ok(None);
        }
        if edid.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0 {
            return Ok(None);
        }
        Ok(Some(edid))
    }

    fn write_input_source(file: &File, feature: u8, input: u8) -> io::Result<()> {
        let mut packet = [0x51, 0x84, 0x03, feature, 0x00, input, 0x00];
        packet[6] = packet.iter().fold(0x6e, |checksum, byte| checksum ^ byte);

        let mut messages = [I2cMessage {
            address: DDC_I2C_ADDRESS,
            flags: 0,
            length: packet.len() as u16,
            buffer: packet.as_mut_ptr(),
        }];
        i2c_transfer(file, &mut messages)
    }

    fn i2c_transfer(file: &File, messages: &mut [I2cMessage]) -> io::Result<()> {
        let mut transfer = I2cTransfer {
            messages: messages.as_mut_ptr(),
            count: messages.len() as u32,
        };

        // SAFETY: `transfer` and every message buffer remain writable and live for the ioctl call;
        // the C-compatible structures match Linux's i2c-dev I2C_RDWR interface.
        let result = unsafe {
            ioctl(
                file.as_raw_fd(),
                I2C_RDWR,
                &mut transfer as *mut I2cTransfer as *mut c_void,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        if result as usize != messages.len() {
            return Err(io::Error::other(format!(
                "I2C transfer completed {result} of {} message(s)",
                messages.len()
            )));
        }
        Ok(())
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod platform {
    use super::*;
    use std::{
        ffi::{c_char, c_int, c_void, CStr, CString},
        ptr, thread,
        time::Duration,
    };

    type IoObject = u32;
    type CfTypeRef = *const c_void;
    type CfStringRef = *const c_void;
    type CfDictionaryRef = *const c_void;
    type CfMutableDictionaryRef = *mut c_void;
    type CfRunLoopRef = *mut c_void;
    type CfRunLoopSourceRef = *const c_void;
    type IoNotificationPortRef = *mut c_void;
    type IoAvCreateFn = unsafe extern "C" fn(*const c_void, IoObject) -> CfTypeRef;
    type IoAvWriteFn = unsafe extern "C" fn(CfTypeRef, u32, u32, *const u8, u32) -> i32;
    type IoServiceNotification = unsafe extern "C" fn(*mut c_void, IoObject);

    const RTLD_LAZY: c_int = 0x1;
    const UTF8_ENCODING: u32 = 0x0800_0100;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const c_char) -> CfMutableDictionaryRef;
        fn IOServiceGetMatchingServices(
            master_port: u32,
            matching: CfDictionaryRef,
            iterator: *mut IoObject,
        ) -> i32;
        fn IOIteratorNext(iterator: IoObject) -> IoObject;
        fn IOObjectRelease(object: IoObject) -> i32;
        fn IOServiceAddMatchingNotification(
            port: IoNotificationPortRef,
            notification_type: *const c_char,
            matching: CfDictionaryRef,
            callback: IoServiceNotification,
            refcon: *mut c_void,
            notification: *mut IoObject,
        ) -> i32;
        fn IONotificationPortCreate(master_port: u32) -> IoNotificationPortRef;
        fn IONotificationPortGetRunLoopSource(port: IoNotificationPortRef) -> CfRunLoopSourceRef;
        fn IONotificationPortDestroy(port: IoNotificationPortRef);
        fn IORegistryEntryCreateCFProperty(
            entry: IoObject,
            key: CfStringRef,
            allocator: *const c_void,
            options: u32,
        ) -> CfTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            string: *const c_char,
            encoding: u32,
        ) -> CfStringRef;
        fn CFStringGetTypeID() -> usize;
        fn CFGetTypeID(value: CfTypeRef) -> usize;
        fn CFStringGetCString(
            value: CfStringRef,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> u8;
        fn CFNumberCreate(
            allocator: *const c_void,
            number_type: isize,
            value: *const c_void,
        ) -> CfTypeRef;
        fn CFDictionarySetValue(
            dictionary: CfMutableDictionaryRef,
            key: CfTypeRef,
            value: CfTypeRef,
        );
        fn CFRelease(value: CfTypeRef);
        fn CFRunLoopGetCurrent() -> CfRunLoopRef;
        fn CFRunLoopAddSource(
            run_loop: CfRunLoopRef,
            source: CfRunLoopSourceRef,
            mode: CfStringRef,
        );
        fn CFRunLoopRun();

        static kCFRunLoopDefaultMode: CfStringRef;
    }

    #[link(name = "System")]
    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    struct CfOwned(CfTypeRef);

    impl Drop for CfOwned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: this wrapper owns a +1 Core Foundation reference.
                unsafe { CFRelease(self.0) };
            }
        }
    }

    struct IoOwned(IoObject);

    impl Drop for IoOwned {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: this wrapper owns an IOKit object reference returned by IOKit.
                unsafe { IOObjectRelease(self.0) };
            }
        }
    }

    struct DynamicLibrary(*mut c_void);

    impl Drop for DynamicLibrary {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle was returned by dlopen and remains live until this drop.
                unsafe { dlclose(self.0) };
            }
        }
    }

    struct IoNotificationPort(IoNotificationPortRef);

    impl Drop for IoNotificationPort {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: this wrapper owns the notification port returned by IONotificationPortCreate.
                unsafe { IONotificationPortDestroy(self.0) };
            }
        }
    }

    struct WatchContext {
        assignments: Vec<DisplayAssignment>,
        dry_run: bool,
    }

    pub(super) fn watch_bolt_receiver(
        assignments: Vec<DisplayAssignment>,
        dry_run: bool,
    ) -> io::Result<usize> {
        // SAFETY: master port 0 selects the system's default IOKit master port.
        let port = unsafe { IONotificationPortCreate(0) };
        if port.is_null() {
            return Err(io::Error::other(
                "IOKit could not create a USB notification port",
            ));
        }
        let port = IoNotificationPort(port);

        let vendor_key = cf_string("idVendor")?;
        let product_key = cf_string("idProduct")?;
        let vendor_id = 0x046d_i32;
        let product_id = 0xc548_i32;
        let vendor_number = cf_number(&vendor_id)?;
        let product_number = cf_number(&product_id)?;
        let service_class = CString::new("IOUSBHostDevice").expect("static class");
        // SAFETY: the service class name is a valid NUL-terminated string.
        let matching = unsafe { IOServiceMatching(service_class.as_ptr()) };
        if matching.is_null() {
            return Err(io::Error::other(
                "IOKit could not create a USB device query",
            ));
        }
        // SAFETY: `matching` is a live mutable IOKit dictionary; all keys and values are live CF objects.
        unsafe {
            CFDictionarySetValue(matching, vendor_key.0, vendor_number.0);
            CFDictionarySetValue(matching, product_key.0, product_number.0);
        }

        // SAFETY: `port` is a live IOKit notification port.
        let source = unsafe { IONotificationPortGetRunLoopSource(port.0) };
        if source.is_null() {
            // The matching dictionary has not yet been transferred to IOKit.
            // SAFETY: `matching` is a live +1 CF dictionary returned by IOServiceMatching.
            unsafe { CFRelease(matching) };
            return Err(io::Error::other(
                "IOKit could not create a USB run-loop source",
            ));
        }
        // SAFETY: CFRunLoopGetCurrent has no preconditions and returns the current thread's run loop.
        let run_loop = unsafe { CFRunLoopGetCurrent() };
        if run_loop.is_null() {
            // SAFETY: `matching` is a live +1 CF dictionary returned by IOServiceMatching.
            unsafe { CFRelease(matching) };
            return Err(io::Error::other(
                "Core Foundation could not get the current run loop",
            ));
        }
        // SAFETY: source belongs to the live notification port; mode is Core Foundation's static default mode.
        unsafe { CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode) };

        let first_match = CString::new("IOServiceFirstMatch").expect("static notification");
        let mut context = WatchContext {
            assignments,
            dry_run,
        };
        let mut iterator = 0;
        // SAFETY: the notification port and context stay live for the run loop; IOKit consumes matching.
        let result = unsafe {
            IOServiceAddMatchingNotification(
                port.0,
                first_match.as_ptr(),
                matching,
                bolt_receiver_added,
                &mut context as *mut WatchContext as *mut c_void,
                &mut iterator,
            )
        };
        if result != 0 {
            return Err(io::Error::other(format!(
                "IOKit USB notification registration failed with code {result}"
            )));
        }
        let iterator = IoOwned(iterator);

        println!("watching USB hotplug events for Logitech Bolt receiver 046d:c548");
        // Drain the initial iterator. This both triggers once when the receiver is already
        // connected and rearms IOKit's notification before the run loop starts.
        // SAFETY: the callback's refcon and iterator are live, and the callback drains the iterator.
        unsafe {
            bolt_receiver_added(&mut context as *mut WatchContext as *mut c_void, iterator.0)
        };
        // SAFETY: CFRunLoopRun blocks the current thread and uses the live source and callback above.
        unsafe { CFRunLoopRun() };
        Ok(0)
    }

    fn cf_string(value: &str) -> io::Result<CfOwned> {
        let value = CString::new(value).expect("static Core Foundation string");
        // SAFETY: the string is NUL-terminated and the returned string is +1 retained.
        let string =
            unsafe { CFStringCreateWithCString(ptr::null(), value.as_ptr(), UTF8_ENCODING) };
        if string.is_null() {
            return Err(io::Error::other(
                "Core Foundation could not create a string",
            ));
        }
        Ok(CfOwned(string))
    }

    fn cf_number(value: &i32) -> io::Result<CfOwned> {
        // kCFNumberSInt32Type is 3 in CoreFoundation's public CFNumberType enum.
        // SAFETY: value points to a live i32 matching the requested CFNumber type.
        let number =
            unsafe { CFNumberCreate(ptr::null(), 3_isize, value as *const i32 as *const c_void) };
        if number.is_null() {
            return Err(io::Error::other(
                "Core Foundation could not create a number",
            ));
        }
        Ok(CfOwned(number))
    }

    unsafe extern "C" fn bolt_receiver_added(refcon: *mut c_void, iterator: IoObject) {
        // SAFETY: IOKit calls this with the WatchContext pointer registered above; the context
        // remains on the stack until CFRunLoopRun returns.
        let Some(context) = (unsafe { refcon.cast::<WatchContext>().as_ref() }) else {
            return;
        };
        let mut matched = false;
        loop {
            // SAFETY: IOKit supplies a live notification iterator.
            let service = unsafe { IOIteratorNext(iterator) };
            if service == 0 {
                break;
            }
            let _service = IoOwned(service);
            matched = true;
        }
        if matched {
            thread::sleep(Duration::from_millis(600));
            if context.dry_run {
                println!("dry-run: Bolt receiver attach detected; no monitor command sent");
                return;
            }
            match switch_all(&context.assignments) {
                Ok(count) => println!(
                    "receiver attach: applied the configured per-display input mapping to {count} endpoint(s)"
                ),
                Err(error) => eprintln!("receiver attach: {error}"),
            }
        }
    }

    pub(super) fn display_labels() -> io::Result<Vec<String>> {
        let service_name = CString::new("DCPAVServiceProxy").expect("static name");
        // SAFETY: IOKit accepts a NUL-terminated service class name and returns an owned matching dictionary.
        let matching = unsafe { IOServiceMatching(service_name.as_ptr()) };
        if matching.is_null() {
            return Err(io::Error::other(
                "IOKit could not create a display-service query",
            ));
        }
        let mut raw_iterator = 0;
        // SAFETY: matching is an owned IOKit dictionary and the output pointer is writable.
        let result = unsafe { IOServiceGetMatchingServices(0, matching, &mut raw_iterator) };
        if result != 0 {
            return Err(io::Error::other(format!(
                "IOKit display enumeration failed with code {result}"
            )));
        }
        let iterator = IoOwned(raw_iterator);
        let key_name = CString::new("Location").expect("static key");
        // SAFETY: a NUL-terminated UTF-8 string is passed to Core Foundation.
        let raw_key =
            unsafe { CFStringCreateWithCString(ptr::null(), key_name.as_ptr(), UTF8_ENCODING) };
        if raw_key.is_null() {
            return Err(io::Error::other("could not create the IOKit property key"));
        }
        let key = CfOwned(raw_key);
        let mut labels = Vec::new();
        loop {
            // SAFETY: iterator is live; a zero result means enumeration is complete.
            let entry = unsafe { IOIteratorNext(iterator.0) };
            if entry == 0 {
                break;
            }
            let entry = IoOwned(entry);
            // SAFETY: entry and key are live; a non-null property is +1 retained.
            let location =
                unsafe { IORegistryEntryCreateCFProperty(entry.0, key.0, ptr::null(), 0) };
            if location.is_null() {
                continue;
            }
            let location = CfOwned(location);
            if is_external_location(&location) {
                labels.push(format!("External Apple DDC endpoint {}", labels.len() + 1));
            }
        }
        Ok(labels)
    }

    pub(super) fn switch_all(assignments: &[DisplayAssignment]) -> io::Result<usize> {
        let (library, create, write) = load_ioav_api()?;

        let service_name = CString::new("DCPAVServiceProxy").expect("static name");
        // SAFETY: IOKit accepts a NUL-terminated service class name and returns an owned matching dictionary.
        let matching = unsafe { IOServiceMatching(service_name.as_ptr()) };
        if matching.is_null() {
            return Err(io::Error::other(
                "IOKit could not create a display-service query",
            ));
        }

        let mut iterator = 0;
        // SAFETY: `matching` is an owned IOKit matching dictionary; IOKit consumes it and initializes iterator.
        let result = unsafe { IOServiceGetMatchingServices(0, matching, &mut iterator) };
        if result != 0 {
            return Err(io::Error::other(format!(
                "IOKit display enumeration failed with code {result}"
            )));
        }
        let iterator = IoOwned(iterator);

        let key_name = CString::new("Location").expect("static key");
        // SAFETY: a NUL-terminated UTF-8 string is passed to Core Foundation.
        let key =
            unsafe { CFStringCreateWithCString(ptr::null(), key_name.as_ptr(), UTF8_ENCODING) };
        if key.is_null() {
            return Err(io::Error::other("could not create the IOKit property key"));
        }
        let key = CfOwned(key);

        let mut targets = Vec::new();
        let mut external_index = 0usize;

        loop {
            // SAFETY: iterator is a live IOKit iterator; a zero result means enumeration is complete.
            let entry = unsafe { IOIteratorNext(iterator.0) };
            if entry == 0 {
                break;
            }
            let entry = IoOwned(entry);

            // SAFETY: entry and key are live IOKit/Core Foundation references; a non-null result is +1 retained.
            let location =
                unsafe { IORegistryEntryCreateCFProperty(entry.0, key.0, ptr::null(), 0) };
            if location.is_null() {
                continue;
            }
            let location = CfOwned(location);
            if !is_external_location(&location) {
                continue;
            }
            external_index += 1;

            targets.push(DisplayTarget {
                id: entry,
                index: external_index,
                external: true,
                connected: true,
            });
        }

        let result = send_input_to_targets(&targets, assignments, |entry, feature, value| {
            // SAFETY: the function pointer was resolved from a loaded Apple framework, and entry is live.
            let service = unsafe { create(ptr::null(), entry.0) };
            if service.is_null() {
                return Err(io::Error::other(
                    "could not open an external display DDC service",
                ));
            }
            let service = CfOwned(service);
            let mut packet = [0x84, 0x03, feature, 0x00, value, 0x00];
            packet[5] = packet.iter().fold(0x6e ^ 0x51, |sum, byte| sum ^ byte);

            // SAFETY: service is live; packet is an initialized buffer valid for its stated length.
            let result =
                unsafe { write(service.0, 0x37, 0x51, packet.as_ptr(), packet.len() as u32) };
            if result != 0 {
                return Err(io::Error::other(format!(
                    "display DDC write returned code {result}"
                )));
            }
            println!("sent input value 0x{value:02x} to an external display");
            thread::sleep(Duration::from_millis(40));
            Ok(())
        });

        drop(targets);
        drop(key);
        drop(iterator);
        drop(library);
        result.map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "no external Apple Silicon DDC services were found; check the display connection and DDC/CI setting",
                )
            } else {
                error
            }
        })
    }

    fn load_ioav_api() -> io::Result<(DynamicLibrary, IoAvCreateFn, IoAvWriteFn)> {
        // IOAVService is an undocumented Apple interface. Depending on the macOS release, its
        // symbols have been observed in CoreDisplay and IOKit, so try both system frameworks.
        let framework_paths = [
            "/System/Library/Frameworks/CoreDisplay.framework/CoreDisplay",
            "/System/Library/Frameworks/IOKit.framework/IOKit",
        ];
        let mut last_error = String::new();

        for path in framework_paths {
            let path = CString::new(path).expect("static framework path");
            // SAFETY: `path` is NUL-terminated and valid for this call.
            let handle = unsafe { dlopen(path.as_ptr(), RTLD_LAZY) };
            if handle.is_null() {
                last_error = format!("could not load {}", path.to_string_lossy());
                continue;
            }
            let library = DynamicLibrary(handle);

            let Some(create) = load_create_symbol(&library) else {
                last_error = format!(
                    "{} does not export IOAVServiceCreateWithService",
                    path.to_string_lossy()
                );
                continue;
            };
            let Some(write) = load_write_symbol(&library) else {
                last_error = format!(
                    "{} does not export IOAVServiceWriteI2C",
                    path.to_string_lossy()
                );
                continue;
            };

            return Ok((library, create, write));
        }

        Err(io::Error::other(format!(
            "could not resolve Apple IOAVService functions: {last_error}"
        )))
    }

    fn load_create_symbol(library: &DynamicLibrary) -> Option<IoAvCreateFn> {
        let name = CString::new("IOAVServiceCreateWithService").expect("static symbol name");
        // SAFETY: the handle is live and the symbol name is NUL-terminated.
        let symbol = unsafe { dlsym(library.0, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: this symbol has the declared C ABI signature on Apple Silicon macOS.
        Some(unsafe { std::mem::transmute::<*mut c_void, IoAvCreateFn>(symbol) })
    }

    fn load_write_symbol(library: &DynamicLibrary) -> Option<IoAvWriteFn> {
        let name = CString::new("IOAVServiceWriteI2C").expect("static symbol name");
        // SAFETY: the handle is live and the symbol name is NUL-terminated.
        let symbol = unsafe { dlsym(library.0, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: this symbol has the declared C ABI signature on Apple Silicon macOS.
        Some(unsafe { std::mem::transmute::<*mut c_void, IoAvWriteFn>(symbol) })
    }

    fn is_external_location(value: &CfOwned) -> bool {
        // SAFETY: `value` is an owned CFType returned by IOKit and these functions accept CFTypeRefs.
        let is_string = unsafe { CFGetTypeID(value.0) == CFStringGetTypeID() };
        if !is_string {
            return false;
        }

        let mut buffer = [0 as c_char; 32];
        // SAFETY: value is a CFString; buffer is writable and its capacity is supplied correctly.
        let converted = unsafe {
            CFStringGetCString(
                value.0,
                buffer.as_mut_ptr(),
                buffer.len() as isize,
                UTF8_ENCODING,
            )
        };
        if converted == 0 {
            return false;
        }
        // SAFETY: CFStringGetCString writes a NUL terminator when it returns nonzero.
        unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes() == b"External"
    }
}
