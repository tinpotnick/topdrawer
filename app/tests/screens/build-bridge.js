// The bridge is built from the shell as it now is, so the screens are
// never tested against stale logic.
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export default function buildBridge() {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
  execFileSync('cargo', ['build', '--quiet', '-p', 'topdrawer-shell', '--example', 'bridge'], { cwd: root, stdio: 'inherit' });
}
