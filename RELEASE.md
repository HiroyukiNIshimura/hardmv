# リリース手順

hardmvは、`vMAJOR.MINOR.PATCH` 形式のGitタグをプッシュすると、GitHub
ActionsがWindows、Linux、macOS向けの配布物を作成してGitHub Releaseへ公開します。

## 対象成果物

- Windows x64
- Linux x64
- macOS Intel x64
- macOS Apple Silicon
- 各成果物の `SHA256SUMS`

## 事前準備

1. `main` ブランチを最新にします。

   ```sh
   git switch main
   git pull --ff-only origin main
   ```

2. 作業ツリーがクリーンか確認します。

   ```sh
   git status --short
   ```

3. [Cargo.toml](Cargo.toml) の `package.version` を更新します。変更がある場合はコミットして `main` へpushします。

   ```sh
   git add Cargo.toml Cargo.lock
   git commit -m "Bump version to 0.2.0"
   git push origin main
   ```

4. ローカル検証を実行します。

   ```sh
   cargo fmt -- --check
   cargo clippy --locked -- -D warnings
   cargo test --locked
   ```

## リリース作成

`Cargo.toml` のバージョンが `0.1.0` の場合は、次のようにタグを作成してpushします。

```sh
git tag -a v0.1.0 -m "hardmv v0.1.0"
git push origin v0.1.0
```

タグと `Cargo.toml` のバージョンが一致しない場合、Workflowは失敗し、Releaseは作成されません。

## 動作確認

1. GitHubのActions画面で `Release` Workflowを開きます。

   https://github.com/HiroyukiNIshimura/hardmv/actions/workflows/release.yml

2. `Validate release`、4種類の `Build`、`Publish GitHub Release` がすべて成功することを確認します。
3. Releases画面にバイナリ4点と `SHA256SUMS` が登録されたことを確認します。

   https://github.com/HiroyukiNIshimura/hardmv/releases

CLIでも確認できます。

```sh
gh run list --workflow release.yml
gh release view v0.1.0
```

## 手動再実行

既存のタグへ対して同じWorkflowを実行する場合:

```sh
gh workflow run release.yml -f tag=v0.1.0
```

同名のGitHub Releaseが既に存在する場合、公開処理は失敗します。再公開が必要な場合は、先に問題のReleaseを削除または修正してから再実行してください。

## 失敗時の対応

### タグとバージョンが一致しない

ローカルタグを削除し、必要ならバージョンを修正して新しいタグを作成します。

```sh
git tag -d v0.1.0
git push origin :refs/tags/v0.1.0
```

タグの削除は、まだ公開Releaseに使われていない場合だけ行ってください。

### テスト、Clippy、フォーマットが失敗した

原因を修正して `main` へpush後、失敗したタグを削除して作り直します。

```sh
cargo fmt
cargo clippy --locked -- -D warnings
cargo test --locked
```

### ビルドまたはRelease作成だけが失敗した

Actions画面で該当runを確認し、必要に応じて `gh run rerun RUN_ID` または `gh workflow run release.yml -f tag=v0.1.0` を実行します。
