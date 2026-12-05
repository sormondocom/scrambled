use clap::{Parser, Subcommand, ValueEnum};
use scrambled_core::WipeMethod;
use scrambled_hal::platform;

#[derive(Parser)]
#[command(name = "scrambled", about = "Open-source, cross-platform secure data erasure")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List storage devices visible to this machine.
    List,
    /// Erase a single device.
    Wipe {
        /// Device path, e.g. /dev/sdb or \\.\PhysicalDrive1
        device: String,
        #[arg(long, value_enum, default_value_t = MethodArg::NistPurge)]
        method: MethodArg,
        /// Show what would happen without erasing anything.
        #[arg(long)]
        dry_run: bool,
        /// Required to target a device the tool thinks is the active boot device.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum MethodArg {
    Zero,
    Random,
    Dod3,
    Dod7,
    NistPurge,
}

impl From<MethodArg> for WipeMethod {
    fn from(m: MethodArg) -> Self {
        match m {
            MethodArg::Zero => WipeMethod::SinglePassZero,
            MethodArg::Random => WipeMethod::SinglePassRandom,
            MethodArg::Dod3 => WipeMethod::Dod3Pass,
            MethodArg::Dod7 => WipeMethod::Dod7Pass,
            MethodArg::NistPurge => WipeMethod::NvmeSanitize,
        }
    }
}

fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Commands::List => list_devices(),
        Commands::Wipe {
            device,
            method,
            dry_run,
            force,
        } => wipe_device(&device, method.into(), dry_run, force),
    };

    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn list_devices() -> scrambled_core::Result<()> {
    let devices = platform::enumerate_devices()?;
    for d in devices {
        println!("{}\t{}\t{}\t{} bytes", d.path, d.model, d.serial, d.size_bytes);
    }
    Ok(())
}

fn wipe_device(
    device: &str,
    method: WipeMethod,
    dry_run: bool,
    force: bool,
) -> scrambled_core::Result<()> {
    println!("target:  {device}");
    println!("method:  {method:?}");
    println!("dry_run: {dry_run}");
    println!("force:   {force}");
    println!();
    println!("backend not implemented yet for this platform - see scrambled-hal");
    Err(scrambled_core::ScrambledError::NotImplemented)
}
