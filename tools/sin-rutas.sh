# Para que lo que se reparte no lleve adentro las carpetas de quien lo armó. Se usa con `.`, con
# `root` puesto.
export RUSTFLAGS="$RUSTFLAGS --remap-path-prefix=$HOME/.cargo/git/checkouts= \
--remap-path-prefix=$HOME/.cargo/registry/src= --remap-path-prefix=$HOME/.rustup= --remap-path-prefix=$root=t4"
export CFLAGS="$CFLAGS -ffile-prefix-map=$HOME/.cargo="
export CXXFLAGS="$CXXFLAGS -ffile-prefix-map=$HOME/.cargo="
