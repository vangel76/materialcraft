# MaterialCraft-Benchmark · Weathered Copper Panels

Gemessen am 10. Dezember 2026 mit dem gespeicherten Testmaterial, 50 Nodes und sechs PBR-Ausgängen. Der gespeicherte Wert für **Weathering** ist 0,27. Die Änderung setzt ihn auf 0,82. Für die 2K-Läufe wurde nur die Auflösung in der Benchmarksitzung geändert.

Ryzen 7 7800X3D, acht Rayon-Threads, GeForce RTX 5090 mit Treiber 620.85.02. Die drei Durchgänge je erfolgreich gemessener Variante liefen nacheinander in wechselnder Reihenfolge. Die Werte zeigen die vom Graph-Evaluator gemessene Zeit als Median mit der beobachteten Spannweite. Jeder Durchgang beginnt in einem frischen Prozess. Für den zweiten Wert wird Weathering geändert und die Vollauflösung erneut angefordert. Für die interaktive Messung hält die Vorschau ihre berechneten Nodes im Speicher. Gemessen wurde die Berechnung der Maps per CLI und per MCP. 3D-Viewport, PNG-Export und App-Start lagen außerhalb der Messung.

CPU und Vulkan verwenden dieselbe neue Binary mit `MATERIALCRAFT_COMPUTE=cpu` beziehungsweise `MATERIALCRAFT_COMPUTE=gpu`. Der Installationsstand verwendet seine Standardeinstellung. Der Abstand zwischen Installationsstand und neuem CPU-Build enthält sämtliche Änderungen zwischen diesen Builds.

## 4096 × 4096

| Variante | Material frisch berechnen | Nach Weathering erneut vollständig berechnen |
|---|---:|---:|
| Installiertes 0.5.0 (`c913d46`) | Abbruch am FX-Map-Pixelbudget | — |
| Neuer Build (`87e4f2ee`), CPU | 15,94 s (15,92 s bis 16,62 s) | 15,95 s (15,93 s bis 16,07 s) |
| Neuer Build (`87e4f2ee`), Vulkan | 3,12 s (3,07 s bis 3,20 s) | 2,96 s (2,93 s bis 3,09 s) |

Vulkan ist im neuen Build **5,11×** so schnell beim ersten Berechnen und **5,39×** so schnell bei einer erneuten Vollberechnung nach der Änderung von Weathering.

Der installierte Stand meldete für **Clouds 2** und **Gaussian Noise** `pattern rendering exceeded its pixel budget`. Beim Öffnen über MCP lieferte dieser Stand eine 512 × 512 große Vorschau für alle sechs Maps. Beide neuen Varianten lieferten dort 4096 × 4096.

## Interaktive Neuberechnung in 4096 × 4096

| Variante | Material frisch für die Vorschau berechnen | Weathering mit geladenem Material ändern |
|---|---:|---:|
| Neuer Build (`87e4f2ee`), CPU | 15,96 s (15,83 s bis 16,04 s) | 1,73 s (1,72 s bis 1,74 s) |
| Neuer Build (`87e4f2ee`), Vulkan | 3,14 s (3,10 s bis 3,22 s) | 1,06 s (1,05 s bis 1,06 s) |

Die Mittelwerte der sechs 4K-Maps wichen zwischen CPU und Vulkan in diesen Durchgängen um höchstens 6e-08 auf der Skala von 0 bis 1 ab.

Die Regleränderung ist **1,63×** so schnell. Im ersten Vulkan-Durchgang kamen 26 sichtbare Nodes aus dem Cache, 23 meldeten CPU und ein Blur lief erneut auf der GPU.

## 2048 × 2048

| Variante | Material frisch berechnen | Nach Weathering erneut vollständig berechnen |
|---|---:|---:|
| Installiertes 0.5.0 (`c913d46`) | 7,64 s (7,62 s bis 7,72 s) | 7,73 s (7,70 s bis 7,80 s) |
| Neuer Build (`87e4f2ee`), CPU | 3,81 s (3,81 s bis 3,89 s) | 3,83 s (3,82 s bis 3,84 s) |
| Neuer Build (`87e4f2ee`), Vulkan | 1,40 s (1,38 s bis 1,40 s) | 0,78 s (0,78 s bis 0,78 s) |

## Was auf der GPU läuft

Der erste vollständige 4K-Lauf zählt **11 GPU-Operationen** über den Hauptgraphen und seine eingebetteten Graphen hinweg. Darin stecken 3 `blur`, 1 `directional_warp`, 6 `fx_map`, 1 `pixel_processor`. Die Kernel-Zahl beträgt 56.

Unter den 50 sichtbaren Nodes meldet der Hauptgraph **6 GPU**, **44 CPU** und **0 Cache**. Unter den CPU-Einträgen sind 6 Output-Nodes, die das Bild weiterreichen. Subgraph-Instanzen können auf der CPU koordiniert werden und intern GPU-Operationen ausführen.

| Sichtbarer GPU-Node | Typ |
|---|---|
| Machined panel grid | `fx_map` |
| Vertical exposure | `pixel_processor` |
| Distort panel seams | `directional_warp` |
| Soften machined edges | `blur` |
| Soften rust islands | `blur` |
| Broad relief approximation | `blur` |

**Clouds 2** brauchte im CPU-Build 8,17 s und im Vulkan-Build 0,27 s für die Instanz einschließlich ihres Untergraphen. Der schräge Directional Blur für die Kratzer blieb im Vulkan-Build auf der CPU und brauchte 0,52 s.

Die GPU-Diagnostik für den ersten 4K-Durchgang meldete 267 MiB Upload und 596 MiB Rücktransfer.

## Messdaten

SHA-256 des gespeicherten 4K-Projekts `e8a6d29e3b0a480f48eeb12e56770ab06fecb90b097968990f9b9076e9cad90d`.

[4K-Messläufe](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/samples-full-4k.jsonl) · [2K-Messläufe](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/samples-full-2k.jsonl) · [Interaktive 4K-Messläufe](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/samples-interactive-4k.jsonl) · [MCP-Vorschau](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/samples-preview.jsonl) · [4K-Abbruch im Installationsstand](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/full.log)

## Wo die Rechenzeit bleibt

Für diese Messung lief derselbe Build `87e4f2ee` mit Vulkan-Timestamps und acht Rayon-Threads. Je Einstellung gab es drei Durchgänge in wechselnder Reihenfolge. Jeder Durchgang berechnet zuerst das gespeicherte Material, ändert dann Weathering von 0,27 auf 0,82 und wechselt zuletzt den Seed in derselben Sitzung. Alle sechs Ausgänge wurden in der jeweils angegebenen Auflösung berechnet.

| Vulkan | Frischer Prozess | Weathering ändern | Seed ändern, Gerät warm | GPU-Operationen im frischen Lauf |
|---|---:|---:|---:|---:|
| 2K, Zweig-Worker automatisch | 1,41 s | 0,26 s | 0,79 s | 7 |
| 2K, ein Zweig-Worker | 1,12 s | 0,27 s | 0,95 s | 11 |
| 4K, Zweig-Worker automatisch | 3,17 s | 1,06 s | 3,17 s | 11 |

### Erster Lauf und Shader

Im frischen Prozess werden das Vulkan-Gerät und die Pipelines beim ersten Bedarf aufgebaut. Beim Pixel Processor wurden in der Standardkonfiguration rund 0,18 s in 2K und 0,14 s in 4K dem Geräteaufbau zugeordnet. Mit warmem Gerät lagen seine 4K-Node-Zeiten beim Seed-Wechsel bei rund 9 ms. Der Treibercache blieb bestehen. Ein frischer 4K-Lauf enthält 56 Kernel-Dispatches für 11 GPU-Operationen. Die Timestamp-Auflösung erfasst Blur und Warp. Die aufgezeichneten Intervalle umfassen deren Compute-Pässe.

### 2K · Der belegte GPU-Executor führt zu CPU-Arbeit

Der parallele Scheduler startet unabhängige Zweige. Die GPU-Ausführung nimmt den Geräte-Lock per `try_lock`. Bei belegtem Lock erhält der Aufrufer keinen GPU-Pfad für diese Operation und kann sie auf der CPU ausführen. Im Vergleich mit einem Zweig-Worker lief der Blur für die Rostflächen auf der GPU und brauchte rund 7 ms statt 219 ms. Clouds 2 brauchte einschließlich seines Untergraphen rund 216 ms statt 885 ms. Der parallele Scheduler gewann beim warmen Seed-Wechsel trotzdem rund 160 ms für den gesamten Graphen.

[Zweig-Scheduler](/home/vangel/data-XFS/worktrees/materialcraft-gpu-node-outputs/crates/eval/src/branch_schedule.rs:16) · [Geräte-Lock](/home/vangel/data-XFS/worktrees/materialcraft-gpu-node-outputs/crates/render/src/compute.rs:169)

### 4K · CPU-Verarbeitung und GPU-Rücktransfers

- Bei der ersten Berechnung entfallen rund 2,32 s auf die als CPU gemeldeten atomaren Nodes. Die Instanzen eingebetteter Graphen sind aus dieser Summe ausgenommen. Der schräge Directional Blur für die Kratzer kostet rund 515 ms. Die beiden Gradients kosten jeweils rund 164 ms. Der Standard-Scheduler nutzt für diesen 4K-Graphen einen Zweig-Worker.
- Nach einem Weathering-Schritt beanspruchen Blend, Gradient Map und Normal zusammen rund 893 ms der 1,06 s. Die CPU-Stichprobe für diese Änderung ordnet rund 26 % der Userspace-Zyklen Blend und 25 % der separaten Normalisierung auf die Ausgabepräzision zu. Die Anteile beziehen sich auf CPU-Zyklen. Die Normalisierung durchläuft die Pixel und bildet ihre 16-Bit-Ausgabepräzision ab.
- Der Blur, der nach Weathering erneut läuft, braucht rund 43 ms bis zum nutzbaren Ergebnis. Die GPU-Timestamps messen rund 1,3 ms für seine Compute-Pässe. Rund 29 ms entfallen auf Vorbereitung und Encoding auf dem Host, rund 15 ms auf die Zeit ab Submit bis zum verfügbaren Host-Bild. Der frische 4K-Lauf verschiebt insgesamt rund 267 MiB zur GPU und 596 MiB zurück. Die Blur-Ausgabe wird abgewartet, gemappt und in ein CPU-Bild kopiert.

[CPU-Rundung auf die Ausgabepräzision](/home/vangel/data-XFS/worktrees/materialcraft-gpu-node-outputs/crates/nodes/src/output_precision.rs:42) · [Synchroner Rücktransfer](/home/vangel/data-XFS/worktrees/materialcraft-gpu-node-outputs/crates/render/src/compute/blur_submission.rs:30)

[GPU-Timestamps und Node-Zeiten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/profile.lDXddO/timings.jsonl) · [CPU-Profil beim Verstellen von Weathering](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/profile.lDXddO/cpu-edit.txt)

## GPU-Kette für Materialfilter

Verglichen wurden der bisherige GPU-Build `87e4f2ee` und der GPU-Materialfilter-Build `65bac5e9`. Beide liefen mit Vulkan auf derselben RTX 5090. Die in der Datei gespeicherten Werte blieben erhalten. Je Testfall gab es drei Durchgänge in wechselnder Reihenfolge. Die Werte zeigen nur die Graph-Berechnung bis alle sechs Maps verfügbar waren.

| Arbeitsschritt | GPU vorher | GPU mit durchgehender Materialfilter-Kette |
|---|---:|---:|
| 2048² · frisch berechnen | 1,39 s (1,39 s bis 1,43 s) | 1,13 s (1,07 s bis 1,31 s) |
| 2048² · Weathering von 0,27 auf 0,82 | 0,26 s (0,26 s bis 0,27 s) | 0,10 s (0,09 s bis 0,13 s) |
| 4096² · frisch berechnen | 3,13 s (3,07 s bis 3,18 s) | 2,19 s (2,18 s bis 2,28 s) |
| 4096² · Weathering von 0,27 auf 0,82 | 1,12 s (1,10 s bis 1,17 s) | 0,28 s (0,28 s bis 0,29 s) |

Der 4K-Reglerlauf ist **3,93×** so schnell.

Blend, Gradient Map, Normal, Levels und Blur reichen unterstützte Zwischenergebnisse als GPU-Puffer weiter. Einfache Uniform-Quellen entstehen direkt auf der GPU. Die Shader runden beim Schreiben auf die Ausgabepräzision des Nodes. Die sechs PBR-Maps sind nach dem Cook als CPU-Bilder verfügbar. Die Vorschau liest kleine Node-Miniaturen direkt vom Gerät zurück.

Beim 4K-Reglerlauf waren es 512 MiB Rücktransfer. Das entspricht den zwei fertigen Farb- und vier fertigen Graustufen-Maps. Das Material speichert die Farb-GPU-Puffer mit gepackten 16-Bit-Kanälen, die Graustufen-GPU-Puffer als 32-Bit-Samples mit der Rundung ihres Node-Formats.

Alle sechs Maps wurden mit Weathering 0,82 als 16-Bit-PNG exportiert und kanalweise verglichen.

| Map | Max. Abstand zum bisherigen GPU-Build in 16-Bit-Stufen | Max. Abstand zur CPU-Referenz in 16-Bit-Stufen |
|---|---:|---:|
| ambientocclusion | 0 | 12 |
| basecolor | 6 | 79 |
| height | 0 | 2 |
| metallic | 1 | 183 |
| normal | 1 | 32 |
| roughness | 1 | 147 |

[A/B-Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-chain.hBvm8r/samples.jsonl) · [Vergleich zum bisherigen GPU-Export](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-chain.hBvm8r/map-deltas-old-gpu-maps.json) · [Vergleich zum CPU-Export](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-chain.hBvm8r/map-deltas.json) · [SHA-256 der getesteten Binärdateien](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-chain.hBvm8r/binaries.sha256)

Geprüft mit nativem GPU-Regressionstest, Release-Build und Clippy. Die Desktop-App hat das 4K-Projekt per MCP geöffnet und alle sechs Maps angezeigt. Beim Umschalten GPU → CPU → GPU wurden 56, 0 und 58 GPU-Dispatches gemeldet. Die getestete CLI zeigt noch den ersten lokalen Commit `7761ac7` in ihren Cargo-Versionsmetadaten. Die Binärdatei-Hashes dokumentieren die tatsächlich verwendeten Builds.

## Verbleibende Kosten im neuen Build

Drei Durchgänge je Variante auf der RTX 5090 mit derselben Änderung von Weathering 0,27 auf 0,82. Nur in den Arbeitskopien wurden die jeweiligen Ausgabe-Nodes durch GPU-Passthroughs ersetzt. Die Varianten rechneten alle 50 Nodes mit denselben 18 GPU-Operationen, 35 Dispatches und 193 MiB Upload. Base Color blieb in allen Varianten als letzter Ausgang am Ende des 4K-Graphen auf der CPU und wartet auf die vorher eingereichten GPU-Pässe.

| 4K nach Änderung von Weathering | Median | Rücktransfer |
|---|---:|---:|
| Sechs Maps zurücklesen | 284 ms | 512 MiB |
| Normal bleibt auf der GPU | 180 ms | 384 MiB |
| Nur Base Color zurücklesen | 148 ms | 128 MiB |

Im vollständigen Lauf brauchen die Ausgabe-Nodes nach den früheren drei A/B-Durchgängen zusammen rund 144 ms. Base Color und Normal zusammen machen davon rund 113 ms aus. In der Kontrollmessung spart das GPU-residente Normal-Ergebnis rund 104 ms insgesamt, während der Normal-Ausgabe-Node selbst rund 53 ms misst. Im CPU-Profil entfielen rund 33 % der erfassten Zyklen auf das Expandieren gepackter Bilder zu `f32`. Der Cache ruft beim Verbuchen `shared_data()` auf und materialisiert damit den Float-Puffer. Pro 4K-RGBA-Map expandiert er 128 MiB auf 256 MiB.

Die frische 4K-Berechnung liegt bei 2,19 s. Der schräge Directional Blur kostet rund 0,52 s auf der CPU. Die drei Noise-Instanzen kosten zusammen rund 0,45 s einschließlich ihrer Untergraphen. Mehrere Blends mit neuen CPU-Quellen benötigen zusammen rund 0,45 s für Host-Vorbereitung und Upload. Der gemessene Geräteaufbau liegt bei rund 0,15 s.

Die 3D-Vorschau rendert die fertigen Material-Maps anschließend auf der CPU. Die Graph-Zeiten oben enden, sobald die Maps vorliegen.

[Kontrollläufe mit GPU-Passthroughs](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-chain.hBvm8r/bottleneck.2ZLRPr/boundary-control.jsonl) · [CPU-Profil beim Verstellen von Weathering](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-chain.hBvm8r/bottleneck.2ZLRPr/perf-all.txt) · [Cache-Buchhaltung](/home/vangel/data-XFS/worktrees/materialcraft-gpu-material-chain/crates/eval/src/cache.rs:119)


## Native 3D-Vorschau auf der GPU

Release-Builds `65bac5e9` und `3e6758f2` auf Linux mit RTX 5090. In beiden Läufen nutzte die Materialberechnung die GPU. Das Material hatte sechs 4096 × 4096 große Ausgänge. Die Kamera zeigte die Kugel in einer 512 × 512 großen OpenPBR-Vorschau mit Tessellation. Über den Steuerkanal wurden dieselben Kamerapositionen und derselbe Weathering-Wert gesetzt.

| Arbeitsschritt | CPU-Vorschau | GPU-Vorschau | Faktor |
| --- | ---: | ---: | ---: |
| Renderzeit der warmen 3D-Ansicht | 48,51 ms | 5,78 ms | 8,40X |
| Kamera ändern bis zum aktualisierten Bild | 104,25 ms | 56,68 ms | 1,84X |
| Weathering ändern bis zum aktualisierten Bild | 606,14 ms | 343,11 ms | 1,77X |

Die Kamera-Zeiten sind Mediane der zwei warmen Positionen bei 73° und 119°. Die erste Position enthielt auf der CPU zusätzliche Vorschauarbeit. Weathering wurde einmal je Build geändert. Die Zeit bis zum Bild umfasst die Abfrage über den Steuerkanal. Screenshots wurden nach den Zeitmessungen abgeholt. Alle vier gemessenen Frames liefen auf dem GPU-Renderer. Wireframe und das Abschalten der GPU wählten den CPU-Renderer. Nach Rückkehr zur vorherigen Einstellung lief die Ansicht wieder auf der GPU.

Der mittlere RGB-Abstand der fünf Bildpaare lag zwischen 0,04 und 0,27 von 255 Stufen. Die 3D-Ansicht übernimmt die Maps auf derselben GPU und rendert dort den Frame. Bei Tessellation liest der Mesh-Worker die Height-Map zurück. Base Color, Normal, Roughness, Metallic und AO können am Gerät bleiben.

[CPU-Bild nach Weathering](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-viewport.ZadZqIBX/cpu-viewport-weathering-0.82.png) · [GPU-Bild nach Weathering](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-viewport.ZadZqIBX/gpu-viewport-weathering-0.82.png) · [Rohdaten CPU](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-viewport.ZadZqIBX/cpu-viewport-result.json) · [Rohdaten GPU](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-viewport.ZadZqIBX/gpu-viewport-result.json)

## GPU-Build 59833088 im Vergleich zum vorherigen Stand

Die unveränderte Projektdatei lief auf Linux mit Vulkan auf der RTX 5090. Der neue Release-Build enthält MaterialCraft #400 (6209f07) und Craft-Libs #7139 (f63253b). Als Referenz liefen dieselbe CLI wie im Abschnitt zur GPU-Materialfilter-Kette und derselbe Desktop-Build 3e6758f2 wie im Abschnitt zur nativen 3D-Vorschau. Alle Zeiten jeweils als Median und Spannweite.

| Graph-Berechnung | Vorher | Neu |
| --- | ---: | ---: |
| 2K, frisch berechnen · ms | 1278 (1264–1289) | 672 (626–854) |
| 2K, Weathering 0,27 → 0,82 · ms | 117 (117–231) | 176 (125–269) |
| 4K, frisch berechnen · ms | 2193 (2184–2516) | 2154 (2131–2162) |
| 4K, Weathering 0,27 → 0,82 · ms | 288 (284–289) | 287 (279–287) |
| 2K, frisch berechnen, ein Zweig-Worker · ms | 864 (856–920) | 842 (819–857) |
| 2K, Weathering 0,27 → 0,82, ein Zweig-Worker · ms | 53 (52–53) | 53 (52–55) |

Mit automatischer Verteilung ist die frische 2K-Berechnung rund **1,90X** so schnell. Der Regler ist dort im Median langsamer und die Läufe streuen. Mit einem Zweig-Worker nutzen beide Builds dieselben GPU-Operationen und die Reglerzeit liegt jeweils bei rund 53 ms. Die 4K-Graph-Zeiten liegen nahe am vorherigen Stand. Beim 4K-Regler schrieben beide CLIs 512 MiB fertig berechneter Maps in den Arbeitsspeicher zurück.

| 3D-Vorschau mit 4K-Maps und 512 × 512 Bild | Vorher | Neu |
| --- | ---: | ---: |
| Kamera drehen bis zum Bild · ms | 58,7 (54,8–66,7) | 58,8 (50,3–67,4) |
| Renderzeit bei diesen Kamerapositionen · ms | 6,00 (5,70–7,31) | 6,03 (5,67–6,93) |
| Weathering ändern bis zum Bild · ms | 333 (282–340) | 309 (286–333) |

Alle 24 gemessenen Frames liefen auf dem GPU-Renderer. Die Screenshots der jeweils gleichen Einstellung hatten identische SHA-256-Hashes. Das Material löste in den gemessenen Graph-Läufen keinen Value-Processor-GPU-Aufruf aus. Die Messung zeigt daher die Leistung des Gesamt-Builds an diesem Material.

[Desktop-Build](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-value-build-59833088/materialcraft) · [Start mit Testmaterial](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-value-build-59833088/start-weathered-copper.sh) · [Graph-Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-value-build-59833088/samples.jsonl) · [2K mit einem Zweig-Worker](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-value-build-59833088/serial-2k.jsonl) · [3D-Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-value-build-59833088) · [SHA-256 der Binärdateien und des Projekts](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-value-build-59833088/binaries.sha256)

## Vollberechnung im Vergleich zum ungepatchten Release

Weathered Copper Panels auf der RTX 5090. Jede Zeile verwendet dieselbe erzwungene Vollberechnung aller sechs Maps. Die Mediane stammen aus je drei Läufen. Der installierte Release wurde am 10. Dezember 2026 gemessen. Die beiden lokalen Builds wurden für diese Tabelle erneut mit demselben Vollauflösungsablauf gemessen.

| Arbeitsschritt | Release 0.5.0 (c913d46) | Vorheriger GPU-Build | Neuer GPU-Build (59833088) |
| --- | ---: | ---: | ---: |
| 2K, frisch berechnen | 7,64 s | 1,25 s | 0,77 s |
| 2K, nach Weathering vollständig neu berechnen | 7,73 s | 0,65 s | 0,50 s |
| 4K, frisch berechnen | Abbruch am FX-Map-Pixelbudget | 2,18 s | 2,12 s |
| 4K, nach Weathering vollständig neu berechnen | — | 2,01 s | 2,00 s |

Der ungepatchte Release liefert im warmen Vorschauablauf 512 × 512. Die warmen 2K-Werte aus dem vorherigen Abschnitt beziehen sich deshalb ausschließlich auf die lokalen GPU-Builds.

[Rohdaten des ungepatchten 2K-Release](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-test-material.c29aRpim/benchmark-4k.P4enmC/samples-full-2k.jsonl) · [Vollauflösungs-Rohdaten der lokalen Builds](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-value-build-59833088/full-compare-release.jsonl)

## GPU-Filter bei parallelen Graph-Zweigen

Im lokalen Fix `65e73158` warten GPU-fähige Filter bei belegtem Executor auf die gemeinsame Gerätesperre. Der bisherige `try_lock()` hat solche Aufträge bei Konkurrenz an den CPU-Pfad abgegeben. Abgebrochene Graph-Berechnungen werden vor der GPU-Arbeit und vor dem CPU-Pfad ausgesondert.

Zehn abwechselnde Release-CLI-Läufe auf der RTX 5090 mit Vulkan und automatischer Zweigverteilung. Jede Variante lief fünfmal mit derselben Projektdatei und denselben sechs geprüften 2K-Ausgaben. Die Zeitwerte zeigen Median und Spannweite.

| 2K-Arbeitsschritt | Vor dem Fix | Mit Fix | Faktor |
| --- | ---: | ---: | ---: |
| Material frisch berechnen | 831 ms (643–2531) | 513 ms (504–576) | 1,62X |
| Weathering von 0,27 auf 0,82 ändern | 176,5 ms (58–318) | 65,5 ms (43–67) | 2,69X |

Beim Verstellen von Weathering liefen vorher je nach Durchgang 8 bis 17 Operationen auf der GPU. Mit dem Fix liefen in jedem Durchgang dieselben 18 Operationen mit 33 GPU-Dispatches und 128 MiB Rücktransfer für die sechs fertigen Maps. Der Hardware-Regressionstest reproduzierte den Fehler mit `try_lock()` und bestand mit der wartenden Sperre. Der neue CLI-Build meldet noch den älteren Versionsstring `5983308`. Die Binärdatei-Hashes unterscheiden die Messstände.

[Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-wait-b694c2a0/auto-2k-ab.jsonl) · [Release-CLI mit Fix](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-wait-b694c2a0/materialcraft-cli) · [SHA-256 der Binärdateien und des Projekts](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-gpu-wait-b694c2a0/binaries.sha256)

## Schräger Directional Blur auf der GPU

Lokaler Commit `79cf7e37` gegenüber `65e73158`. Der schräge Directional Blur für normalisierte Graustufen mit Kachelung in beiden Richtungen verwendet denselben Abtastplan wie die CPU. Die Vorverzerrung, die Filterung entlang der Achse und die Rückverzerrung laufen auf dem Gerät. Alle fünf Läufe pro Auflösung nutzten den GPU-Pfad ohne Rücktransfer am Filter. Durch das GPU-residente Ergebnis liefen im selben Graphen sieben statt fünf Levels-Nodes auf der GPU.

Gleiche Projektdatei, RTX 5090 mit Vulkan und automatische Zweigverteilung. Je fünf abwechselnde Release-CLI-Läufe mit GPU-Präferenz. Gemessen wurde die Zeit, bis alle sechs Maps berechnet waren. Ein gesonderter Lauf je Auflösung bestätigte dieselbe GPU-Auswahl und null Rücktransfer am Filter mit den Standardeinstellungen.

| Arbeitsschritt | Vorher | Mit GPU-Filter |
| --- | ---: | ---: |
| 2K, frisch berechnen | 542 ms (500–565) | 499 ms (493–526) |
| 4K, frisch berechnen | 2,14 s (2,12–2,15) | 1,47 s (1,46–1,48) |
| 4K, Weathering 0,27 → 0,82 | 286 ms | 288 ms |

Der Hardwaretest für vier Winkel in U8/U16 lief mit abgesenkten GPU-Pufferlimits bitgenau gegen die CPU. Der isolierte Filterausgang des großen Materials wich um höchstens drei 16-Bit-Stufen bei 2K und zwei bei 4K ab. Über alle fertigen Maps war die größte Abweichung 16 von 65.535 Stufen. Pro Map wichen höchstens 0,021 % der Kanalsamples ab. Der Vergleich verwendet die bisherige GPU-CLI als Referenz für den übrigen Graphen. Beide CLIs geben noch den älteren Versionsstring `5983308` aus. Die Messstände sind durch ihre Binärdatei-Hashes belegt.

[Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-oblique-gpu/oblique-ab.jsonl) · [Automatische GPU-Auswahl](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-oblique-gpu/oblique-auto-routing.jsonl) · [Vergleich der sechs Maps](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-oblique-gpu/export-deltas.json) · [Isolierter Filterausgang](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-oblique-gpu/blur-output-deltas.json) · [Binärdatei-Hashes](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-oblique-gpu/binaries.sha256)

## GPU-residente FX-Maps und Pixel-Processor-Ausgaben

Lokaler Stand `20ca7b47` gegenüber `79cf7e37`. Unterstützte FX-Maps und normalisierte Graustufen-Pixelprogramme geben ihr Ergebnis als GPU-Puffer weiter. Eine weitere FX-Map kann denselben Puffer als kompatiblen Hintergrund verwenden. Dadurch laufen bei Weathered Copper Panels elf von 13 Levels-Nodes auf der GPU. Beim vorherigen Stand waren es sieben.

Je fünf abwechselnde Release-CLI-Läufe auf der RTX 5090 mit Vulkan und GPU-Präferenz. Die Zeitwerte messen die vollständige Ausgabe aller sechs Maps. Rücktransfer und Upload gelten für die frische Berechnung einschließlich der fertigen CLI-Ausgaben.

| Arbeitsschritt | Vorher | Mit GPU-residenten Generatoren |
| --- | ---: | ---: |
| 2K, frisch berechnen | 502 ms | 448 ms |
| 4K, frisch berechnen | 1,50 s | 1,11 s |
| 4K, Weathering 0,27 → 0,82 | 295 ms | 267 ms |
| 4K, Rücktransfer | 1.044 MiB | 788 MiB |
| 4K, Upload | 652 MiB | 353 MiB |

[Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-resident-generators/gpu-generators-ab.jsonl) · [Binärdatei-Hashes](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-resident-generators/binaries.sha256) · [GPU-Node-Inventar](/home/vangel/Projects/Linux-FIXING/materialcraft-tests/GPU-NODE-COVERAGE.md)

## Alle Levels-Nodes des Testmaterials auf der GPU

Lokaler Stand `9bf03020` gegenüber `20ca7b47`. Levels verarbeitet kompatible normalisierte Grau- und Farbeingaben auf der GPU. Kleine bereits GPU-residente Eingaben umgehen die Größenheuristik und bleiben auf dem Gerät. HSL, Schärfen, Kanaltausch und Graustufenkonvertierung liefen in getrennten Hardware-Pixelvergleichen in derselben Pipeline. Diese vier Filter sind im Benchmarkmaterial nicht enthalten.

Je drei abwechselnde Release-CLI-Läufe auf der RTX 5090 mit Vulkan und GPU-Präferenz. In jedem Lauf kamen alle sechs Maps in voller Auflösung an.

| Arbeitsschritt | Vorher | Mit GPU-Levels |
| --- | ---: | ---: |
| 2K, frisch berechnen | 448 ms | 441 ms |
| 4K, frisch berechnen | 1,09 s | 1,02 s |
| GPU-Levels-Nodes | 11 von 13 | 13 von 13 |

Alle 41 pixelberechnenden Nodes auf der obersten Graph-Ebene melden GPU-Ausführung. Die übrigen neun Einträge sind drei verschachtelte Graphen und sechs Output-Brücken. Die CLI liest die sechs fertigen Maps zurück.

[2K-Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-point-filters/point-filters-2048.jsonl) · [4K-Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-point-filters/point-filters-4096.jsonl) · [Binärdatei-Hashes](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-point-filters/binaries.sha256)

## Warps und kompatible Untergraphen behalten ihre GPU-Puffer

Lokaler Stand `0d3e97c0` gegenüber `9bf03020`. Warp und Directional Warp rechnen normalisierte Grau- und Farbeingaben mit gleicher Rastergröße auf der GPU und reichen das Ergebnis weiter. Ein Untergraph übernimmt einen GPU-Puffer direkt, wenn Größe, Kanaltyp und tatsächliche Speicherpräzision übereinstimmen. Der Evaluator-Test prüft die Identität des Puffers und die Aktualisierung des Cache-Schlüssels nach einer Eingabeänderung.

Je drei abwechselnde Release-CLI-Läufe auf der RTX 5090 mit Vulkan und GPU-Präferenz. Die frische Berechnung umfasst alle sechs Maps. Der Directional Warp selbst meldet jetzt bei 2K und 4K null Rücktransfer. Der Rücktransfer des Gesamtgraphs enthält das Lesen der fertigen Maps durch die CLI.

| Arbeitsschritt | Vorher | Mit GPU-Pufferübergabe |
| --- | ---: | ---: |
| 2K, frisch berechnen | 433 ms | 390 ms |
| 4K, frisch berechnen | 1,02 s | 0,83 s |
| 4K, Rücktransfer | 788 MiB | 532 MiB |

Alle sechs exportierten PNG16-Maps sind bei 2K und 4K jeweils bytegleich zum vorherigen Build.

[2K-Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-resident-warps/resident-warp-2048.jsonl) · [4K-Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-resident-warps/resident-warp-4096.jsonl) · [Export-Hashes](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-resident-warps/exports.sha256.json) · [Binärdatei-Hashes](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-resident-warps/binaries.sha256)

## 11. Dezember 2026 · Abschluss der lokalen Integration

Lokaler Stand `b04462bc`. Er enthält den Blur ohne Kopie der Basisebene (`ca7e5934`), MaterialCraft #400 mit Stand `a6c3fb72`, den Craft-Libs-Pin `51719917` und die GPU-Darstellung der 2D-Ansicht (`7368e700`). Verglichen wurden alle Varianten, deren Binärdateien noch vorhanden sind. Alle sechs Binärdateien sind byteweise verschieden. Die beiden gespeicherten Kopien von `0d3e97c` sind identisch.

Gleiche Projektdatei, Ryzen 7 7800X3D, RTX 5090 mit Vulkan, acht Rayon-Threads und ein frischer Prozess je Lauf. Jeder Lauf berechnet das Material vollständig, setzt Weathering von 0,27 auf 0,82 und berechnet erneut vollständig (`graph.cook` mit `full`). Je Variante und Auflösung gab es zwei Läufe in umgekehrter Reihenfolge. Die Werte sind der Mittelwert, in Klammern stehen beide Läufe. Der Spitzenwert des Arbeitsspeichers gilt für den ganzen Prozess mit beiden Berechnungen. Die Maschine war nicht eigens ruhig gestellt.

| Variante | 4K frisch | 4K nach Weathering vollständig | 2K frisch | 2K nach Weathering vollständig | Spitzen-RSS 4K / 2K | GPU-Nodes im Hauptgraphen |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Installiertes 0.5.0 (`c913d46`) | Abbruch am FX-Map-Pixelbudget | Abbruch | 7,68 s (7,70 / 7,67) | 7,64 s (7,65 / 7,63) | 9.562 / 1.293 MiB | 0 von 50 |
| `87e4f2ee`, CPU | 15,83 s (15,86 / 15,80) | 15,84 s (15,89 / 15,78) | 3,85 s (3,87 / 3,83) | 3,81 s (3,83 / 3,78) | 4.648 / 1.535 MiB | 0 von 50 |
| `87e4f2ee`, Vulkan | 3,30 s (3,57 / 3,03) | 2,96 s (2,94 / 2,98) | 1,39 s (1,39 / 1,38) | 0,78 s (0,77 / 0,78) | 4.951 / 1.858 MiB | 6 / 5 von 50 |
| `0d3e97c`, bisherige Basis | 0,86 s (0,88 / 0,85) | 0,70 s (0,70 / 0,70) | 410 ms (415 / 405) | 268 ms (272 / 264) | 1.702 / 1.093 MiB | 41 von 50 |
| `ca7e593`, Blur ohne Basiskopie | 0,84 s (0,85 / 0,84) | 0,70 s (0,71 / 0,70) | 395 ms (393 / 397) | 263 ms (263 / 263) | 1.684 / 1.111 MiB | 41 von 50 |
| **`b04462bc`, neuer Stand** | **0,87 s (0,91 / 0,83)** | **0,70 s (0,70 / 0,70)** | **380 ms (394 / 366)** | **275 ms (265 / 286)** | **1.724 / 1.109 MiB** | **41 von 50** |

Der installierte Stand meldete bei 4K wie am 10. Dezember für **Clouds 2** und **Gaussian Noise** `pattern rendering exceeded its pixel budget`. Er brauchte bis dahin rund 30,2 s und 9,3 GiB Arbeitsspeicher. Bei 87e4f2ee mit Vulkan liefen bei 4K sechs und bei 2K fünf Hauptgraph-Nodes auf der GPU. Bei den drei neueren Ständen sind es jeweils alle 41 pixelberechnenden Nodes. Die übrigen neun Einträge sind drei verschachtelte Graphen und sechs Output-Brücken.

| Faktor des neuen Stands `b04462bc` | 4K frisch | 4K nach Weathering | 2K frisch | 2K nach Weathering |
| --- | ---: | ---: | ---: | ---: |
| gegenüber 0.5.0 (`c913d46`) | — (Abbruch) | — (Abbruch) | **20,2×** | **27,7×** |
| gegenüber `87e4f2ee` Vulkan | **3,80×** | **4,22×** | **3,64×** | **2,82×** |
| gegenüber `87e4f2ee` CPU | 18,2× | 22,6× | 10,1× | 13,9× |
| gegenüber `0d3e97c` | 0,99× | 1,00× | 1,08× | 0,97× |

Gegenüber `0d3e97c` liegen alle Unterschiede innerhalb der Streuung von zwei Läufen. Auf diesem Material bringen der Blur ohne Basiskopie und die GPU-Darstellung der 2D-Ansicht keine messbare Änderung der CLI-Zeit. Die 2D-Ansicht ist in der CLI nicht beteiligt. Der Blur-Kandidat `ca7e593` lag bei 4K 1,03× und bei 2K 1,04× vor `0d3e97c`.

### Transfers je frischer Berechnung

| Variante | Upload 4K | Rücktransfer 4K | Upload 2K | Rücktransfer 2K | deviceCopyBytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Installiertes 0.5.0 | — | — | — | — | nicht gemeldet |
| `87e4f2ee`, CPU | 0 | 0 | 0 | 0 | nicht gemeldet |
| `87e4f2ee`, Vulkan | 266,6 MiB | 596,0 MiB | 69,6 MiB | 112,0 MiB | nicht gemeldet |
| `0d3e97c` | 97,8 MiB | 532,0 MiB | 32,2 MiB | 133,0 MiB | nicht gemeldet |
| `ca7e593` | 97,8 MiB | 532,0 MiB | 32,2 MiB | 133,0 MiB | 0 |
| `b04462bc` | 97,8 MiB | 532,0 MiB | 32,2 MiB | 133,0 MiB | 0 |

Die vollständige Neuberechnung nach Weathering verschiebt bei den drei neueren Ständen dieselben Mengen. Bei 87e4f2ee mit Vulkan waren es bei 2K 76,9 MiB Upload und 133,0 MiB Rücktransfer. `0d3e97c` kopiert die Blur-Basisebene noch auf dem Gerät, zählt diese Kopie aber nicht. Erst ab `ca7e593` gibt es den Zähler. Er steht dort in beiden Auflösungen auf null. Bei 4K entfallen 512 MiB des Rücktransfers der neueren Stände auf die sechs fertigen Maps, die die CLI liest. Alle drei melden 46 GPU-Operationen, bei 4K mit 101 und bei 2K mit 94 Dispatches.

### Exportgleichheit

Alle sechs Maps wurden je Variante als 16-Bit-PNG in 4K und 2K exportiert. Die Exporte von `ca7e593` und `b04462bc` sind in beiden Auflösungen bytegleich zu `0d3e97c`. Die `0d3e97c`-Exporte stimmen auch mit den Hashes vom Vortag überein. 0.5.0 und 87e4f2ee mit CPU und Vulkan weichen bei allen sechs Maps ab, wie nach den bekannten Abständen der früheren Stände zu erwarten war. 0.5.0 bricht den 4K-Export am Pixelbudget von Clouds 2 ab.

Geprüft vor dem Build: `cargo fmt`, Clippy mit `-D warnings` für render und ui-egui, Release-Tests von materialcraft-render (19 + 19), 17 Gerätetests von render seriell auf Vulkan, 37 `view2d::`-Bibliothekstests von ui-egui seriell einschließlich der acht GPU-Darstellungstests und `cargo xtask layers`. In den Integrationstests von ui-egui scheitern nur die zwei schon vorher fehlschlagenden Tests `view2d::select_output_switches_between_the_graph_outputs` und `resolution::selecting_4k_cooks_and_displays_4k_material_maps`.

[Rohdaten](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-final-20261211/final-ab.jsonl) · [Zusammenfassung](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-final-20261211/summary.txt) · [Messskript](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-final-20261211/final.py) · [Export-Hashes](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-final-20261211/exports.sha256.json) · [Binärdatei-Hashes](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-final-20261211/binaries.sha256) · [Binärvergleich mit `cmp`](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-final-20261211/cmp.txt) · [Release-CLI](/home/vangel/data-XFS/worktrees/_review-rounds/materialcraft-final-20261211/materialcraft-cli)
