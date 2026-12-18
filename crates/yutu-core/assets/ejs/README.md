# yt-dlp EJS challenge solver

Verbatim copies of `yt.solver.lib.min.js` and `yt.solver.core.min.js`
from [yt-dlp/ejs](https://github.com/yt-dlp/ejs) **0.8.0** (the
`yt-dlp-ejs` Python package). They solve the `n` and signature
challenges on signed-in YouTube Music stream URLs
(`crates/yutu-core/src/premium_player.rs`), run by Deno or Node in
their permission sandbox.

- `yt.solver.core.min.js`: Unlicense.
- `yt.solver.lib.min.js`: Unlicense, bundling meriyah 6.1.4 (ISC) and
  astring (MIT); their license texts are in the file's header comment.

SHA3-512, matching yt-dlp's `jsc/_builtin/vendor/_info.py` for 0.8.0
when copied (the test `bundled_solver_matches_the_pinned_copy` pins
the files by SHA-1 so they never drift unnoticed):

- lib: `8420c259ad16e99ce004e4651ac1bcabb53b4457bf5668a97a9359be9a998a789fee8ab124ee17f91a2ea8fd84e0f2b2fc8eabcaf0b16a186ba734cf422ad053`
- core: `ee5b307d07f55e91e4723edf5ac205cc877a474187849d757dc1322e38427b157a9d706d510c1723d3670f98e5a3f8cbcde77874a80406bd7204bc9fea30f283`

To update: copy both files from a newer `yt-dlp-ejs`, update
`SOLVER_VERSION` and the SHA-1 pins in that test, and this list.
