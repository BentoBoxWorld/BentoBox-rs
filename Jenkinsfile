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
      steps {
        // Advisory until the code is formatted; then drop catchError.
        catchError(buildResult: 'SUCCESS', stageResult: 'UNSTABLE') {
          sh 'cargo fmt --all -- --check'
        }
      }
    }
    stage('Lint') {
      steps { sh 'cargo clippy --workspace --all-targets --locked' }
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
          cargo build -p bentobox-plugin --target wasm32-wasip3 --release --locked \
            --no-default-features --features oneblock --target-dir target/oneblock
          cp target/oneblock/wasm32-wasip3/release/bentobox.wasm dist/bentobox-oneblock.wasm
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
