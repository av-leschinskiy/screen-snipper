{
  runCommand,
  makeWrapper,
  nodejs_24,
}:

runCommand "doc-atoms-0.2.0"
  {
    nativeBuildInputs = [ makeWrapper ];
    meta.mainProgram = "doc-atoms";
  }
  ''
    mkdir -p "$out/lib/doc-atoms" "$out/share/doc-atoms" "$out/bin"
    tar xzf ${./runtime.tgz} -C "$out/lib/doc-atoms"
    cp ${./runtime.tgz} "$out/share/doc-atoms/runtime.tgz"
    cp ${./default.nix} "$out/share/doc-atoms/default.nix"
    makeWrapper ${nodejs_24}/bin/node "$out/bin/doc-atoms" \
      --add-flags "$out/lib/doc-atoms/dist/cli.js"
    "$out/bin/doc-atoms" --version
  ''
