/**
 * A path a hook receives, in the spelling the tests key their files by. On Windows the engine
 * makes each path absolute in Windows form before a hook sees it: `/home/tester/x` reaches
 * `fs.exists` as `D:\home\tester\x`. This drops the drive and turns `\` into `/`, so a test's
 * files, keyed by Unix paths, are found on every OS. A Unix path comes back unchanged.
 */
export function testPath(path: string): string {
  return path.replace(/^[A-Za-z]:(?=[\\/])/, '').replace(/\\/g, '/')
}
