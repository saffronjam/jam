#!/usr/bin/env python3
"""Recover a crashed Ghostty compiler invocation on a hosted Mac."""
import os
import signal
import subprocess
import sys

args = sys.argv[1:]
status = subprocess.run(['zig', *args]).returncode
if (status in (-signal.SIGABRT, -signal.SIGSEGV) and args[:1] == ['build']
        and '-Demit-lib-vt=true' in args):
    print(f'Zig terminated with {signal.Signals(-status).name} building libghostty-vt. '
          'Retrying once with one build job.', file=sys.stderr, flush=True)
    os.execlp('zig', 'zig', *args, '-j1')
sys.exit(status if status >= 0 else 128 - status)
