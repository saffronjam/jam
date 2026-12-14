"""One private OpenSSH connection per setup or observation phase."""
import subprocess


def options(control):
    # These options are never written to the SSH configuration Jam reads.
    return ["-S", str(control), "-oControlMaster=auto", "-oControlPersist=60"]


def close(control):
    if control.exists():
        subprocess.run(["/usr/bin/ssh", "-F", "/dev/null", "-S", str(control), "-O", "exit",
                        "jam-fixture"], check=True, capture_output=True, timeout=5)
