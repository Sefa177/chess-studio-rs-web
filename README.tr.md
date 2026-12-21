# Chess Studio (web) v3.10.3

**Türkçe** | [English](README.md)

Tarayıcıda Stockfish'e karşı oyna ve PGN oyunlarını incele. Rust ve egui ile yazıldı, WebAssembly'ye derlendi.

**Canlı:** https://sefa177.github.io/chess-studio-rs-web/

## Kullanım

Canlı siteyi güncel bir masaüstü tarayıcıda aç (Chrome, Edge, Firefox veya WebAssembly destekli Safari). Kurulum yoktur; Stockfish motoru sayfayla birlikte yüklenir (sağ panelde önce "Loading engine…" yazar, sonra oynayabilirsin). Arayüz İngilizcedir.

**Stockfish'e karşı oynamak**
1. **ELO** kaydırıcısıyla motor gücünü seç (1320-3190).
2. **Play White** veya **Play Black** ile tarafını seç (yeni oyun başlar). Sıfırdan başlamak için **New Game**'e bas.
3. Taşı tıklayıp hedef kareye tıkla ya da sürükle-bırak. Piyon terfisinde açılan pencereden taşı seç.
4. `H` (**Hint**) ile ipucu oku göster, **Undo** ile hamleni geri al, **Flip Board (F)** ile tahtayı çevir, **Resign** ile pes et.
5. Oyun bitince **Review Game** ile oyunu incele, **Download PGN** ile kaydet.

**Bir oyunu analiz etmek**
1. **Load PGN & Analyze…** ile bir `.pgn` dosyası aç ya da **Paste FEN / PGN…** ile metin yapıştırıp **Load**'a bas. Yıldızlı düğme örnek bir oyunu yükler.
2. **Review depth** ile analiz hızını seç: **Quick** (pozisyon başına 400 bin düğüm) veya **Deep** (2 milyon düğüm). İlerleme "Analyzing n/toplam" olarak görünür; **Cancel** analizi durdurur.
3. Hamleler arasında `Sol` / `Sağ` okları ya da hamle listesiyle gez. Her hamlenin rozeti (`!!`, `!`, `★`, `?!`, `?`, `??`...), motorun en iyi hamlesi (ok) ve Beyaz / Siyah doğruluk yüzdesi gösterilir.
4. **Retry Mistakes** ile hatalarını tekrar çöz, **Play From Here** ile o pozisyondan Stockfish'e karşı devam et.

**Diğer**
- **Copy FEN**: konumun FEN'ini panoya kopyalar.
- **SF vs SF Duel**: iki Stockfish'i farklı ELO'larla birbirine karşı oynatır.
- **Dark Theme / Light Theme**: temayı değiştirir.
- **Sound: On/Off (M)**: sesi açıp kapatır.

## Özellikler

- Beyaz veya Siyah olarak oyna, motor gücü 1320–3190 ELO
- Sabit düğüm bütçesiyle (hızlı 400 bin, derin 2 milyon) MultiPV 2 PGN analizi; chess.com tarzı etiketler (Muhteşem, Harika, En iyi, Mükemmel, İyi, Kitap, Hatalı, Kaçırma, Yanlış, Büyük hata, Kurnaz) ve doğruluk
- Pozisyon tabanlı açılış lookup'ı, transpozisyonlarla; CC0 Lichess açılış verisinden ECO ve ad
- Geri al, incelenen pozisyondan oyna, hatalarını tekrar çöz
- FEN kopyala, FEN / PGN yapıştır, ipucu oku, sesler
- Tuşlar: `F` çevir, `M` sessiz, `H` ipucu, incelemede oklar / Home / End

## Derleme

Rust, Node.js (npm) ve bir POSIX kabuğu gerekir.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./build.sh
python3 -m http.server -d dist 8080
```

`wasm-bindgen-cli` sürümü `Cargo.lock` içindeki `wasm-bindgen` sürümüyle aynı olmalıdır.

## Yayınlama

`main`'e push edince GitHub Pages'e derlenir ve yayınlanır. **Settings → Pages → Source** ayarını bir kez **GitHub Actions** yap.

## İnceleme hesapları

Skorlar Beyaz'ın centipawn'ından hamleyi yapan oyuncunun bakış açısına çevrilir; centipawn ±1000 ile sınırlanır (%97,5), mat skorları %100 / %0 olur.
Hamle kaybı, hamleden önceki ve sonraki win% farkının negatif olmayan değeridir. Hamle doğruluğu
`clamp(103.1668 * exp(-0.04354 * winLoss) - 3.1669 + 1, 0, 100)` formülüyle bulunur. Oyun doğruluğu Lichess formülüdür: hamle doğruluklarının harmonik
ortalaması ile tüm oyunun win% dizisindeki kayan pencerelerin oynaklığıyla ağırlıklandırılmış ortalamanın ortalaması; kitap hamleleri %100 sayılır.
Ayarlanabilir kayıp eşikleri, Harika / Muhteşem / Kaçırma / Kurnaz kuralları ve oynaklık penceresi `src/review.rs` içindedir.

Pakete dahil `data/openings/a.tsv`–`e.tsv` dosyaları
[`lichess-org/chess-openings`](https://github.com/lichess-org/chess-openings) deposundan CC0 verilerdir. `build.rs` SAN
satırlarını FEN'in ilk dört alanına göre sıralı, kompakt bir pozisyon tablosuna derler; çalışma zamanında ağ erişimi kullanılmaz.
WebAssembly açılış dizini yaklaşık 260 KB'tır.

## Lisanslar

- Bu proje: GPL-3.0-or-later (`LICENSE` dosyasına bak)
- Motor: [Stockfish.js](https://github.com/nmrugg/stockfish.js) 19.0.2, GPL-3.0, derleme sırasında indirilir
- Yazı tipi: DejaVu Sans (`assets/DejaVu-LICENSE.txt` dosyasına bak)
- Açılış verisi: [lichess-org/chess-openings](https://github.com/lichess-org/chess-openings), CC0 1.0
