# hardmv

ファイルシステムを物理空間として操作するRust製TUIです。`mv`の代わりに、重力に逆らって、ファイルを押したり投げたりしてディレクトリの箱へ仕分けます。
超絶使いづらいファイル移動のみのファイルマネージャーです。

![alt text](images/sample.gif)

## 実行

### Release版

[Releases](https://github.com/HiroyukiNIshimura/hardmv/releases/latest) から、
使用する環境に合ったファイルをダウンロードして展開します。

- Windows x64: `hardmv-vX.Y.Z-x86_64-pc-windows-msvc.zip`
- Linux x64: `hardmv-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz`
- Intel Mac: `hardmv-vX.Y.Z-x86_64-apple-darwin.tar.gz`
- Apple Silicon Mac: `hardmv-vX.Y.Z-aarch64-apple-darwin.tar.gz`

PowerShell:

```powershell
Expand-Archive hardmv-vX.Y.Z-x86_64-pc-windows-msvc.zip -DestinationPath hardmv
.\hardmv\hardmv.exe C:\path\to\directory
```

Linux / macOS:

```sh
tar -xzf hardmv-vX.Y.Z-*.tar.gz
chmod +x hardmv
./hardmv /path/to/directory
```

初期状態はドライランです。実際にファイルを移動する場合は、パスより前に
`--apply` を指定します。

```sh
./hardmv --apply /path/to/directory
```

macOSで「開発元を確認できない」と表示された場合は、Finderでバイナリを
右クリックして「開く」を選ぶか、実行権限の付与後に次のコマンドで実行します。

```sh
xattr -d com.apple.quarantine hardmv
```

### ソースから実行

```sh
cargo run -- /path/to/directory
```

初期状態は安全な**ドライラン**です。実際にファイルを移動するには `--apply` を付けます。

```sh
cargo run -- --apply /path/to/directory
```

## リリース

`Cargo.toml` のバージョンと同じ `vMAJOR.MINOR.PATCH` タグをpushすると、
GitHub Actionsがテスト後にWindows x64、Linux x64、macOS Intel、macOS Apple
Silicon向けバイナリをビルドし、GitHub Releaseへ公開します。

```sh
git tag v0.2.0
git push origin v0.2.0
```

タグと `Cargo.toml` のバージョンが一致しない場合や、テスト・lintが失敗した
場合、リリースは作成されません。

詳しい事前確認、失敗時の対応、再実行方法は [RELEASE.md](RELEASE.md) を参照してください。

## 操作

- 矢印キー / HJKL: 選択中のファイルを押す
- Shift + 矢印: 強く投げる
- Tab: ファイルを選択
- Space: 箱の中にある選択ファイルを仕分ける
- マウスドラッグ: ファイルをつかんで動かし、離すと仕分ける
- G: 重力のON/OFF（初期状態はON）
- M: フォルダの入れ替わり移動のON/OFF（初期状態はON）
- R: ディスクから位置を初期化
- Q / Esc: 終了

## 物理表現

- 大きいファイルほど質量が大きく、動きにくい
- 最近更新されたファイルは赤、1日以内は黄、それ以外はシアン
- 30日以上更新されていないファイルは薄暗く、埃をかぶる
- 壁で反射する
- フォルダは次の配置へ滑らかに移動して順番に入れ替わり、Mキーで動きを止められる
- 初期状態で重力が有効になっており、ファイルは床に落下する
- 床に着いたファイルは3段に分けて表示され、選択中のファイル名はステータス欄にも表示される

ファイルは箱を通り抜けられるため、左列が奥の箱を遮りません。箱の中でSpaceを押すか、マウスドラッグを終了すると移動が確定します。確定時は移動先を中央通知に3秒間表示し、対象フォルダを緑色で強調します。箱は複数列で重力床より上に自動配置されます。同名ファイルが既にある場合は上書きせず、移動を拒否します。
