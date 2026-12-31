# Разработка и проверка

Rust 2024 workspace, resolver3, committed Cargo.lock. `rust-toolchain.toml` выбирает stable с rustfmt/clippy; `rust-version=1.88` задаёт нижний предел, который отдельно проверен `cargo +1.88.0 check --workspace --all-targets --locked` на macOS/aarch64; это compile check, не отдельный полный runtime прогон MSRV. Bundled SQLite требует доступного C toolchain. Приложение не зависит от ncurses и не загружает контент при старте.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
cargo +1.88.0 check --workspace --all-targets --locked
```

Не путайте planned CI с локальной проверкой: текущая среда macOS/aarch64. Linux/macOS/Windows должны собираться и запускать tests в CI; интерактивные особенности Windows Terminal/ConPTY требуют отдельного smoke test.

## Воспроизводимые случаи

`data/replays/` содержит correction, split-accent, omission-extra, deadline, practice-pause и strict fixtures. Они выполняются через `typing replay path.json`; terminal не нужен. `scenario --actions path.json` принимает массив `TimedAction { at_us, action }`, где action — serde enum, например `"Backspace"` или `{ "Text": "é" }`. `Tick` обязателен для записи окончания timed session, если нет финальной клавиши. Timestamps монотонны и воспроизводят приём событий приложением, не аппаратную клавиатуру.

```sh
cargo test -p typing-core
cargo run -p typing-app -- scenario --text 'café niño' --interval-us 100000
cargo run -p typing-app -- replay data/replays/deadline.json
cargo run -p typing-app -- --data-dir /tmp/typing-check doctor
```

Core tests проверяют correction/attempt accuracy/final credit, границы слов и extras, pending accents, equality deadline, pauses, controls, exact word count, максимальную длительность, course prerequisites/strict partial failure, adaptive locks/confusion/retyping, диапазоны viewport и property инварианты. UI проверяет layout constraints, focus, long labels, Unicode mapping и snapshots нескольких размеров. Store проверяет транзакции, дедупликацию, импорт/backup/schema/error paths. PTY tests проверяют поведение реального TUI и cleanup; не заменяйте их только TestBackend snapshots.

## Правила расширения

При изменении метрик или формы курса согласуйте изменение версии/миграцию. Новый InputAction должен работать одинаково live/replay. Не используйте системные часы/файлы в core и render. Никогда не восстанавливайте text marks по zip raw typed с target: omissions меняют индексы. Сохраняйте ошибки попыток при correction, но не выдавайте повторный конечный speed/skill credit. Переводы длиннее английских должны участвовать в responsive tests.

Приватные fixtures с набранным текстом не коммитьте без проверки. Используйте отдельный `--data-dir` для интеграционных опытов. Старые stats и backup пользователя не удаляйте при очистке build artifacts. Full replay явно включается через `--record`, обычные логи не должны содержать текст задания/ввода.

Измеряйте release workload на зафиксированном окружении, отдельно startup/core/layout/diff/terminal transport. Оптимизации мотивируйте профилем; application unsafe запрещён. Документация benchmark должна указывать construction/finalization/allocations, если они входят в timing.

## Установка и packaging

`make release/debug/test/fmt/clippy/check/pty/install` делегируют Cargo и Unix PTY harness. Установщик `./install.sh --prefix DIR` помещает binary в DIR/bin; default — PREFIX или $HOME/.local. `--no-build` используется installer smoke test. Bundled assets не требуют отдельного копирования. Скрипт не устанавливает системные зависимости и не использует sudo/ncurses. CI содержит stable+1.88 matrix для Linux/macOS/Windows, а Unix jobs дополнительно проверяют PTY и installer.


## Styled visual QA

Export the actual styled Ratatui buffers, then render and audit the complete
400-frame matrix (five screens, five sizes, two languages, eight appearance
settings, including combined focus and separate input):

```sh
cargo run -p typing-ui --example visual_frames -- /tmp/typing-visual-qa/cells
python3 tests/scripts/render_visuals.py --input /tmp/typing-visual-qa/cells --check
```

The renderer needs Pillow and a monospace TrueType font. If necessary, install
Pillow into a Python virtual environment and use that environment's Python.
Menlo on macOS and DejaVu Sans Mono on Linux are detected automatically; use
`--font /path/to/font.ttf` elsewhere. PNGs, HTML views, the gallery and style/geometry
audit reports appear in `/tmp/typing-visual-qa/screenshots`. `--check` exits nonzero
on missing backgrounds, incomplete matrices, geometry or tiny-screen identity
regressions. Regenerate both JSON and PNGs after UI changes: older screenshots
are stale even when existing filenames match. See [visual-qa.md](visual-qa.md)
for the rendering contract and limits.
