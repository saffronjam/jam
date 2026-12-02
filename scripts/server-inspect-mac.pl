# Inspect the SSH user's daemon without requiring developer tools or installing Jam.
use strict;
use warnings;
use Cwd qw(abs_path);
use JSON::PP;
use Socket qw(AF_UNIX SOCK_STREAM sockaddr_un);
use Errno qw(ENOENT ECONNREFUSED);
use Fcntl qw(:DEFAULT :flock O_NOFOLLOW);
use File::Path qw(make_path);
use MIME::Base64 qw(decode_base64);
use POSIX qw(setsid WNOHANG);

sub output {
    open(my $pipe, '-|', @_) or die "Run $_[0]: $!";
    local $/;
    my $value = <$pipe> // '';
    close($pipe) or die "$_[0] failed";
    $value =~ s/[\r\n]+$//;
    return $value;
}
sub metadata {
    open(my $file, '<', $_[0]) or die "Read $_[0]: $!";
    local $/;
    return decode_json(<$file>);
}
sub inspect {
    my $runtime = $ENV{XDG_RUNTIME_DIR} // output('/usr/bin/getconf', 'DARWIN_USER_TEMP_DIR');
    $runtime =~ s{/+$}{};
    my $sock = $ENV{JAM_SOCKET} // "$runtime/jam-$</jamd.sock";
    my $state = $ENV{JAM_STATE_DIR} // "$ENV{HOME}/Library/Application Support/Jam";
    my $base = "$state/servers/current";
    my $version = output('/usr/bin/sw_vers', '-productVersion');
    my %r = (platform => 'macos', distro => 'apple', system => "macOS $version",
        arch => output('/usr/bin/uname', '-m'), socket => $sock, persistent => JSON::PP::true,
        installed => JSON::PP::false, running => JSON::PP::false);
    $r{problem} = 'Jam requires Apple Silicon and macOS 14 or later.'
        unless $r{arch} eq 'arm64' && (split(/\./, $version))[0] >= 14;
    my @apps = defined($ENV{JAM_DAEMON}) ? ($ENV{JAM_DAEMON})
        : ("$ENV{HOME}/Applications/Jam.app/Contents/MacOS/jamd", '/Applications/Jam.app/Contents/MacOS/jamd');
    for my $daemon ("$base/jamd", @apps) {
        next unless -e $daemon;
        my $info = decode_json(output($daemon, '--build-info'));
        $r{installed} = JSON::PP::true;
        $r{installed_info} = $info;
        $r{installed_version} = $info->{release_version};
        $r{installed_executable} = abs_path($daemon);
        last;
    }
    die 'Incomplete managed installation' if (-l $base || -e $base) && !-x "$base/jamd";
    if (-d "$state/server-actions") {
        opendir(my $actions, "$state/server-actions") or die $!;
        for my $id (sort readdir($actions)) {
            next unless $id =~ /^[a-f0-9-]{36}$/ && -f "$state/server-actions/$id/transaction.json";
            my $receipt = metadata("$state/server-actions/$id/transaction.json");
            next if $receipt->{phase} =~ /^(committed|rolled_back)$/;
            $r{recovery} = { id => $id, phase => $receipt->{phase} };
            last;
        }
    }
    socket(my $peer, AF_UNIX, SOCK_STREAM, 0) or die $!;
    if (connect($peer, sockaddr_un($sock))) {
        # Darwin SOL_LOCAL / LOCAL_PEERPID identifies the peer of this connection.
        my $pid = unpack('i', getsockopt($peer, 0, 2) // die 'Cannot identify socket owner');
        my $exe = output('/bin/ps', '-ww', '-p', "$pid", '-o', 'comm=');
        $exe =~ s/^\s+//;
        die 'Socket is not owned by jamd' unless $exe =~ m{/jamd$} && -x $exe;
        $r{identity} = { pid => $pid, executable => abs_path($exe),
            start => output('/bin/ps', '-p', "$pid", '-o', 'lstart=') };
        $r{running} = JSON::PP::true;
        my $file = $sock; $file =~ s{/[^/]+$}{/release.json};
        my $live = -f $file ? metadata($file) : {};
        $r{info} = ($live->{pid} // -1) == $pid ? $live : decode_json(output($exe, '--build-info'));
        $r{runtime_version} = $r{info}->{release_version};
    } elsif (!$!{ENOENT} && !$!{ECONNREFUSED}) {
        die "Cannot inspect Jam socket: $!";
    }
    return \%r;
}

# A stopped app-bundled daemon can predate the standalone management CLI.
# Serialize its explicit start with desktop startup, replacement and recovery.
sub start_installed {
    my ($expected) = @_;
    my $state = $ENV{JAM_STATE_DIR} // "$ENV{HOME}/Library/Application Support/Jam";
    umask 0077;
    make_path($state, { mode => 0700 });
    sysopen(my $lock, "$state/server-action.lock", O_RDWR | O_CREAT | O_NOFOLLOW, 0600) or die $!;
    flock($lock, LOCK_EX | LOCK_NB) or die 'Another server action is running';
    my $live = inspect();
    my $codec = JSON::PP->new->canonical;
    die 'Installation changed. Inspect again' if $live->{running} || $live->{problem} || $live->{recovery}
        || !$live->{installed} || $live->{installed_executable} ne $expected->{installed_executable}
        || $codec->encode($live->{installed_info}) ne $codec->encode($expected->{installed_info});
    my $pid = fork();
    die "Cannot start server: $!" unless defined $pid;
    unless ($pid) {
        close $lock;
        setsid() >= 0 or die $!;
        open(STDIN, '<', '/dev/null') or die $!;
        sysopen(STDOUT, "$state/jamd.log", O_WRONLY | O_APPEND | O_CREAT | O_NOFOLLOW, 0600) or die $!;
        open(STDERR, '>&', STDOUT) or die $!;
        exec {$live->{installed_executable}} $live->{installed_executable} or die $!;
    }
    for (1..200) {
        die 'Server exited during startup. Inspect jamd.log' if waitpid($pid, WNOHANG) == $pid;
        socket(my $peer, AF_UNIX, SOCK_STREAM, 0) or die $!;
        if (connect($peer, sockaddr_un($live->{socket}))) {
            my $owner = unpack('i', getsockopt($peer, 0, 2) // die 'Cannot identify server');
            die 'Another server started during startup' unless $owner == $pid;
            return;
        }
        select(undef,undef,undef,0.05);
    }
    die 'Timed out waiting for server startup';
}

if (@ARGV) {
    start_installed(decode_json(decode_base64($ARGV[0])));
} else {
    print encode_json(inspect()), "\n";
}
