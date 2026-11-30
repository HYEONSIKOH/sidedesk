import SwiftUI

/// 작은 칸의 모양. 글자는 기준 크기에 칸 넓이 비율(`scale`)을 곱한다.
struct MiniSize {
    /// 폭이 높이의 1.6배 이상: 한 줄로 놓는다
    let wide: Bool
    /// 폭 130 이하
    let narrow: Bool
    /// 높이 92 이하이고 한 줄이 아님
    let low: Bool
    /// 칸이 기준 칸(바형 폰의 작은 칸)보다 넓은 만큼 글자를 키운다. 1~1.6
    let scale: CGFloat

    init(width: CGFloat, height: CGFloat) {
        wide = width >= height * 1.6
        narrow = width <= 130
        low = height <= 92 && !wide
        scale = MiniSize.scale(width: width, height: height)
    }

    /// 기준 칸 넓이의 제곱근(바형 폰 가로의 작은 칸 약 137x120)
    static func scale(width: CGFloat, height: CGFloat) -> CGFloat {
        min(1.6, max(1, (max(width, 0) * max(height, 0)).squareRoot() / 128))
    }

    /// 큰 숫자
    var num: CGFloat { (narrow ? 27 : 30) * scale }
    /// 이름
    var name: CGFloat { (narrow ? 15 : 16) * scale }
    var unit: CGFloat { MiniSize.unit * scale }
    var mark: CGFloat { MiniSize.mark * scale }
    static let label: CGFloat = 14
    static let unit: CGFloat = 15
    static let mark: CGFloat = 22
}

private struct MiniScaleKey: EnvironmentKey {
    static let defaultValue: CGFloat = 1
}

extension EnvironmentValues {
    /// 지금 작은 칸의 글자 배율. 라벨처럼 크기를 받지 않는 글자가 읽는다.
    var miniScale: CGFloat {
        get { self[MiniScaleKey.self] }
        set { self[MiniScaleKey.self] = newValue }
    }
}

/// 작은 칸 틀. 첫째는 위 왼쪽, 둘째는 아래 왼쪽(위아래로 벌림). 한 줄이면 양 끝으로 벌린다.
struct MiniTile<First: View, Second: View, Behind: View>: View {
    var background: Color?
    @ViewBuilder var behind: () -> Behind
    @ViewBuilder var first: (MiniSize) -> First
    @ViewBuilder var second: (MiniSize) -> Second
    @Environment(\.palette) private var palette

    var body: some View {
        GeometryReader { proxy in
            let size = MiniSize(width: proxy.size.width, height: proxy.size.height)
            let (h, v): (CGFloat, CGFloat) = size.low ? (11, 9) : size.narrow ? (12, 11) : (14, 12)
            ZStack {
                behind()
                Group {
                    if size.wide {
                        HStack(spacing: 10) {
                            first(size)
                            Spacer(minLength: 0)
                            second(size)
                        }
                    } else {
                        VStack(alignment: .leading, spacing: 0) {
                            first(size)
                            Spacer(minLength: 0)
                            second(size)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(.horizontal, h)
                .padding(.vertical, v)
                .environment(\.miniScale, size.scale)
            }
            .frame(width: proxy.size.width, height: proxy.size.height)
        }
        .background(background ?? palette.side)
        .clipShape(RoundedRectangle(cornerRadius: 20))
    }
}

extension MiniTile where Behind == EmptyView {
    init(background: Color? = nil, @ViewBuilder first: @escaping (MiniSize) -> First, @ViewBuilder second: @escaping (MiniSize) -> Second) {
        self.init(background: background, behind: { EmptyView() }, first: first, second: second)
    }
}

/// 작은 칸의 큰 숫자. 단위(% 등)는 15 로 붙인다.
struct MiniNum: View {
    let text: String
    var unit: String?
    let size: MiniSize
    @Environment(\.palette) private var palette

    var body: some View {
        (Text(text).font(.system(size: size.num, weight: .medium))
            + Text(unit ?? "").font(.system(size: size.unit, weight: .medium)))
            .tracking(-0.9)
            .foregroundStyle(palette.ink)
            .lineLimit(1)
            .fixedSize()
    }
}

/// 작은 칸의 흐린 라벨(14)
struct MiniLabel: View {
    let text: String
    @Environment(\.palette) private var palette
    @Environment(\.miniScale) private var scale

    var body: some View {
        Text(text).font(.system(size: MiniSize.label * scale, weight: .medium)).foregroundStyle(palette.muted).lineLimit(1)
    }
}

/// 작은 칸의 이름(16, 좁으면 15). 낮거나 한 줄이면 한 줄, 아니면 두 줄까지
struct MiniName: View {
    let text: String
    let size: MiniSize
    @Environment(\.palette) private var palette

    var body: some View {
        Text(text)
            .font(.system(size: size.name, weight: .medium))
            .foregroundStyle(palette.ink)
            .lineLimit(size.low || size.wide ? 1 : 2)
            .multilineTextAlignment(.leading)
    }
}
