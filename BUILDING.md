# Building

To build beaver, linking to ruby dynamically. The ruby version picked will be the
one available from PATH. Any other ruby release with the same minor version will
work with this executable.

```sh
cargo build --release
```

## Static linking to ruby

**Ruby needs to be installed as a static library**

*using ruby-build*
```sh
export RUBY_CONFIGURE_OPTS="--enable-static"
ruby-build -d 3.4.1 ~/.rubies
```

**Build the library with static-ruby feature enabled**

```sh
cargo build --release --features static-ruby
```
