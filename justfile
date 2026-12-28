# what there is
default:
    @just --list

# all programs, as they are installed
build:
    cargo build --release --locked

# one program from the sources, for example: just run tide
run app *args:
    cargo run -p reef-{{ app }} -- {{ args }}

# what the CI looks at
check: fmt lint test

# are the sources formatted
fmt:
    cargo fmt --all --check

# clippy, every warning is an error
lint:
    cargo clippy --workspace --all-targets --locked -- -D warnings

# the tests, in a home of their own
test *args:
    scripts/test.sh {{ args }}

# build, then install for this user
install prefix=(home_directory() / ".local"): build
    scripts/install.sh install --prefix {{ quote(prefix) }}

# take the programs away; settings and notes stay
uninstall prefix=(home_directory() / ".local"):
    scripts/install.sh uninstall --prefix {{ quote(prefix) }}

# do the commit messages follow the rules
commits range="HEAD":
    scripts/check-commits.sh {{ quote(range) }}
