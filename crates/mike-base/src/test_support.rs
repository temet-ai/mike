use std::path::Path;

use nix::sys::stat::Mode;

pub fn make_pipe(path: &Path) -> nix::Result<()> {
    nix::unistd::mkfifo(path, Mode::S_IRUSR | Mode::S_IWUSR)
}
