# PowerKnot

Vectorworksのような製図ソフトを目指す試作です。Rust と egui（eframe）で作っています。

## 試作1でできること
- 直線（2）、四角形（4）、選択（X）
- 端点・中点・グリッドへのスナップ（吸い付く距離は下のバーで調整）
- ホイールで拡大縮小、中ボタンまたはスペース＋ドラッグで移動
- 情報パレット：幅・高さ、基準点つきの位置、まとめて／1つずつ編集
- 属性パレット：線の太さ

## 構成
- `src/model.rs` 図形データと計算（画面から切り離した土台）
- `src/main.rs` 画面

## 動かし方
```
cargo run --release
```
Windows用の実行ファイルは Linux から `cargo build --release --target x86_64-pc-windows-gnu`（mingw-w64 が必要）でも作れます。
