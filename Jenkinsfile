// Jenkins (CodeMC) build for BentoBox-rs. Use a Pipeline or Multibranch Pipeline job
// pointed at this repo. Needs no Rust on the agent: rustup is installed into the job
// workspace on the first build and reused after, as long as the workspace is kept.
pipeline {
  agent any
  options {
    timestamps()
    buildDiscarder(logRotator(numToKeepStr: '30', artifactNumToKeepStr: '10'))
    timeout(time: 30, unit: 'MINUTES')
  }
  environment {
    RUSTUP_HOME = "${WORKSPACE}/.ci/rustup"
    CARGO_HOME  = "${WORKSPACE}/.ci/cargo"
    PATH        = "${WORKSPACE}/.ci/cargo/bin:${PATH}"
    CARGO_TERM_COLOR = 'never'
  }
  stages {
    stage('Toolchain') {
      steps {
        sh '''
          if [ ! -x "$CARGO_HOME/bin/rustup" ]; then
            curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
              | sh -s -- -y --no-modify-path --profile minimal --default-toolchain none
          fi
          rustup toolchain install   # reads rust-toolchain.toml
          rustc --version
        '''
      }
    }
    stage('Format') {
      steps { sh 'cargo fmt --all -- --check' }
    }
    stage('Lint') {
      steps { sh 'cargo clippy --workspace --all-targets --locked -- -D warnings' }
    }
    stage('Test') {
      steps { sh 'cargo test --workspace --locked' }
    }
    stage('Build') {
      steps {
        sh '''
          rm -rf dist && mkdir -p dist
          cargo build -p bentobox-plugin --target wasm32-wasip3 --release --locked
          cp target/wasm32-wasip3/release/bentobox.wasm dist/bentobox.wasm
          # A file for each game mode, with the addons: the same as in .github/workflows/build.yml.
          for game in oneblock bskyblock acidisland; do
            cargo build -p bentobox-plugin --target wasm32-wasip3 --release --locked \
              --no-default-features --features "$game,level,warps,challenges,invswitcher"
            cp target/wasm32-wasip3/release/bentobox.wasm "dist/bentobox-$game.wasm"
          done
          ls -l dist
        '''
      }
    }
  }
  post {
    success {
      archiveArtifacts artifacts: 'dist/*.wasm', fingerprint: true
    }
  }
}
