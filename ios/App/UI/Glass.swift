import SwiftUI

/// 바탕의 색 덩어리(안드로이드 `Glass.kt` 와 같은 값). 자리는 바탕 크기에 대한 비율, 반지름은 긴 변에 대한 비율
private struct Blob {
    let x: Double
    let y: Double
    let r: Double
    let color: Color
}

private let darkBlobs = [
    Blob(x: 0.1, y: 0.08, r: 0.75, color: Color(hex: 0x2F64A8).opacity(0.55)),
    Blob(x: 0.95, y: 0.4, r: 0.6, color: Color(hex: 0x2A8C86).opacity(0.4)),
    Blob(x: 0.35, y: 1, r: 0.7, color: Color(hex: 0xB8733A).opacity(0.32)),
]

private let lightBlobs = [
    Blob(x: 0.1, y: 0.08, r: 0.75, color: Color(hex: 0x8DB6E6).opacity(0.75)),
    Blob(x: 0.95, y: 0.4, r: 0.6, color: Color(hex: 0x9ED8CF).opacity(0.65)),
    Blob(x: 0.35, y: 1, r: 0.7, color: Color(hex: 0xF2C08C).opacity(0.6)),
]

/// 앱 바탕. 유리 판이 이 바탕을 비친다. 쉬는 화면처럼 유리가 꺼진 색 한 벌이면 바탕색만 칠한다.
struct Ground: View {
    @Environment(\.palette) private var palette

    var body: some View {
        GeometryReader { proxy in
            let unit = max(proxy.size.width, proxy.size.height)
            ZStack {
                palette.ground
                if palette.glass {
                    ForEach(Array((palette.dark ? darkBlobs : lightBlobs).enumerated()), id: \.offset) { _, blob in
                        RadialGradient(
                            colors: [blob.color, blob.color.opacity(0)],
                            center: UnitPoint(x: blob.x, y: blob.y),
                            startRadius: 0,
                            endRadius: blob.r * unit
                        )
                    }
                }
            }
        }
        .ignoresSafeArea()
    }
}

/// 유리 판. iOS 26 은 시스템 유리, 그 아래는 흐림 재질에 흰 막과 빛나는 테두리를 얹는다.
private struct GlassPanel<S: Shape>: ViewModifier {
    let shape: S
    let tint: Color?
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        if !palette.glass {
            content.background(shape.fill(palette.panel)).clipShape(shape)
        } else if #available(iOS 26, *) {
            content.clipShape(shape).glassEffect(.regular.tint(tint), in: shape)
        } else {
            content
                .background {
                    ZStack {
                        shape.fill(palette.dark ? .ultraThinMaterial : .thinMaterial)
                        shape.fill(Color.white.opacity(palette.dark ? 0.04 : 0.25))
                        if let tint { shape.fill(tint) }
                        shape.stroke(
                            LinearGradient(
                                colors: [
                                    .white.opacity(palette.dark ? 0.38 : 0.95),
                                    .white.opacity(0.04),
                                    .white.opacity(palette.dark ? 0.14 : 0.45),
                                ],
                                startPoint: .top,
                                endPoint: .bottom
                            ),
                            lineWidth: 2.4
                        )
                    }
                }
                .clipShape(shape)
        }
    }
}

extension View {
    /// 유리 판. tint 는 일이 있는 칸처럼 판에 물들일 색이다.
    func glass(_ shape: some Shape, tint: Color? = nil) -> some View {
        modifier(GlassPanel(shape: shape, tint: tint))
    }
}

extension View {
    /// 색이 없으면 유리 판, 있으면 그 색으로 칠한 판. 바깥이 이미 판인 칸은 .clear 를 준다.
    @ViewBuilder
    func glassOr(_ fill: Color?, in shape: some Shape) -> some View {
        if let fill {
            background(shape.fill(fill)).clipShape(shape)
        } else {
            glass(shape)
        }
    }
}
