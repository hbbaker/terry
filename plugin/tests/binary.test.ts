import { expect, test } from 'claude-code/testing'

import { binaryFromSettings, homeDir, unquote } from '../hooks/binary'

/** The settings `terry install` writes: `configure` in src/install.rs, with `bash` and `edit` hooks. */
function settingsWith(binary: string): string {
  return JSON.stringify({
    hooks: {
      PreToolUse: [
        { matcher: 'Read', hooks: [{ type: 'command', command: '/usr/local/bin/other-hook' }] },
        { matcher: 'Bash', hooks: [{ type: 'command', command: `${binary} gate bash`, timeout: 90 }] },
        { matcher: 'Edit|Write', hooks: [{ type: 'command', command: `${binary} gate edit`, timeout: 30 }] },
      ],
    },
  })
}

test('should read the binary of the Bash gate hook', () => {
  expect(binaryFromSettings(settingsWith('/Users/a/.cargo/bin/terry'))).toBe('/Users/a/.cargo/bin/terry')
})

test('should undo the quotes shell_quote puts around a path with a space or a quote', () => {
  expect(binaryFromSettings(settingsWith("'/Users/a b/.cargo/bin/terry'"))).toBe('/Users/a b/.cargo/bin/terry')
  expect(binaryFromSettings(settingsWith("'/Users/o'\\''neil/.cargo/bin/terry'"))).toBe("/Users/o'neil/.cargo/bin/terry")
})

test('should return null when no hook is the Bash gate', () => {
  expect(binaryFromSettings(JSON.stringify({ hooks: { PreToolUse: [] } }))).toBeNull()
  expect(binaryFromSettings(JSON.stringify({ permissions: { ask: [] } }))).toBeNull()
  expect(binaryFromSettings(JSON.stringify({ hooks: { PreToolUse: [{ hooks: [{ command: 'ls gate bash' }] }] } }))).toBeNull()
})

test('should return null when the settings are not JSON or not the expected shape', () => {
  expect(binaryFromSettings('{ not json')).toBeNull()
  expect(binaryFromSettings('[]')).toBeNull()
  expect(binaryFromSettings(JSON.stringify({ hooks: { PreToolUse: 'Bash' } }))).toBeNull()
  expect(binaryFromSettings(JSON.stringify({ hooks: { PreToolUse: [{ hooks: [{ command: 5 }] }] } }))).toBeNull()
})

test('should read a Windows binary, which hook_command writes with a drive letter and /', () => {
  expect(binaryFromSettings(settingsWith('C:/Users/a/.cargo/bin/terry.exe'))).toBe('C:/Users/a/.cargo/bin/terry.exe')
  expect(binaryFromSettings(settingsWith("'C:/Users/a b/.cargo/bin/terry.exe'"))).toBe('C:/Users/a b/.cargo/bin/terry.exe')
})

test('should take only an absolute path', () => {
  expect(binaryFromSettings(settingsWith('terry'))).toBeNull()
  expect(binaryFromSettings(settingsWith('target/release/terry'))).toBeNull()
  expect(binaryFromSettings(settingsWith('terry.exe'))).toBeNull()
  expect(binaryFromSettings(settingsWith('C:terry.exe'))).toBeNull()
})

test('should take only a binary named terry', () => {
  expect(binaryFromSettings(settingsWith('/usr/local/bin/terrys'))).toBeNull()
  expect(binaryFromSettings(settingsWith('C:/bin/terry.cmd'))).toBeNull()
})

test('should find home in USERPROFILE, then HOME, as the gate does', () => {
  expect(homeDir(undefined, '/Users/a')).toBe('/Users/a')
  expect(homeDir('C:\\Users\\a', '/c/Users/a')).toBe('C:\\Users\\a')
  expect(homeDir('', '/home/a')).toBe('/home/a')
  expect(homeDir(undefined, undefined)).toBeNull()
})

test('should refuse text that shell_quote could not have written', () => {
  expect(unquote('')).toBeNull()
  expect(unquote('/a b/terry')).toBeNull()
  expect(unquote("'/a'b/terry'")).toBeNull()
  expect(unquote('/a/terry')).toBe('/a/terry')
})
