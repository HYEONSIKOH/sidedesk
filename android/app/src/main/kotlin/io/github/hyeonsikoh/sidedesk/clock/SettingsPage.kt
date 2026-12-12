package io.github.hyeonsikoh.sidedesk.clock

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.hyeonsikoh.sidedesk.BuildConfig
import io.github.hyeonsikoh.sidedesk.rest.KeepOn
import io.github.hyeonsikoh.sidedesk.rest.RestAfter
import io.github.hyeonsikoh.sidedesk.rest.RestPanel
import io.github.hyeonsikoh.sidedesk.rest.Vibration
import io.github.hyeonsikoh.sidedesk.ui.Palette
import io.github.hyeonsikoh.sidedesk.ui.Theme
import io.github.hyeonsikoh.sidedesk.ui.fit
import kotlinx.coroutines.delay

const val SETTINGS = "settings"
const val SETTINGS_BACK = "settings-back"

/** 이보다 넓으면 왼쪽에 분류, 오른쪽에 항목을 둔다. 좁으면 분류를 위에 탭으로 둔다. */
private val SIDE_BY_SIDE = 460.dp

private enum class Tab(val label: String) { Clock("시계"), Display("화면"), Vibrate("진동"), Computers("컴퓨터"), About("정보") }

/**
 * 톱니(또는 시계 길게 누르기)로 여는 설정. 큰 판 전체를 쓴다.
 * 고르면 바로 저장되고, 왼쪽 위 뒤로 단추로 닫는다.
 */
@Composable
fun SettingsPage(clock: ClockState, actions: PickActions, rest: RestPanel?, modifier: Modifier = Modifier) {
    val tabs = if (rest != null) Tab.entries else listOf(Tab.Clock, Tab.Computers, Tab.About)
    var picked by rememberSaveable { mutableStateOf(Tab.Clock) }
    // 화면과 진동 탭이 사라지면(rest 없음) 시계 탭으로 돌아간다.
    val tab = if (picked in tabs) picked else Tab.Clock
    BoxWithConstraints(modifier.fillMaxSize().testTag(SETTINGS)) {
        val side = maxWidth * 0.28f
        if (maxWidth >= SIDE_BY_SIDE) {
            Row(Modifier.fillMaxSize()) {
                Column(Modifier.width(side).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Back(actions.done)
                    Spacer(Modifier.height(6.dp))
                    tabs.forEach { SideTab(it.label, it == tab) { picked = it } }
                }
                Spacer(Modifier.width(18.dp))
                Body(tab, clock, actions, rest, Modifier.weight(1f).fillMaxHeight())
            }
        } else {
            Column(Modifier.fillMaxSize()) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Back(actions.done)
                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        tabs.forEach { TopTab(it.label, it == tab) { picked = it } }
                    }
                }
                Spacer(Modifier.height(10.dp))
                Body(tab, clock, actions, rest, Modifier.weight(1f).fillMaxWidth())
            }
        }
    }
}

@Composable
private fun Body(tab: Tab, clock: ClockState, actions: PickActions, rest: RestPanel?, modifier: Modifier) {
    Column(modifier.verticalScroll(rememberScrollState()).padding(top = 4.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        when (tab) {
            Tab.Clock -> {
                Group("시계 모양") { Choices(Face.entries, clock.face, Face::label, actions.setFace) }
                Group("테마") { Choices(Theme.entries, clock.theme, { if (it == Theme.Light) "라이트" else "다크" }, actions.setTheme) }
            }
            Tab.Display -> if (rest != null) {
                Group("화면 켜 두기") { Choices(KeepOn.entries, rest.state.keepOn, KeepOn::label, rest.setKeepOn) }
                Group("자동으로 어둡게") { Choices(RestAfter.entries, rest.state.restAfter, RestAfter::label, rest.setRestAfter) }
                Group(null) { SwitchRow("알림이 오면 화면 켜기", rest.state.wakeOnAlert, rest.setWakeOnAlert) }
            }
            Tab.Vibrate -> if (rest != null) {
                Group("진동 세기", if (rest.canSetStrength) null else "이 폰은 진동 세기를 바꿀 수 없습니다") {
                    Choices(Vibration.entries, rest.state.vibration, Vibration::label, rest.setVibration)
                }
            }
            Tab.Computers -> Group("등록된 컴퓨터", "지운 컴퓨터와 다시 연결하려면 그 컴퓨터에서 다시 등록해야 합니다") {
                if (clock.computers.isEmpty()) {
                    InfoRow("등록된 컴퓨터가 없습니다", "")
                }
                clock.computers.forEachIndexed { i, computer ->
                    if (i > 0) Divider()
                    ComputerLine(computer, actions.forgetComputer)
                }
            }
            Tab.About -> Group(null) { InfoRow("버전", "SideDesk ${BuildConfig.VERSION_NAME}") }
        }
    }
}

/** 제목 아래 한 덩어리. 줄 사이는 얇은 선으로 나눈다. */
@Composable
private fun Group(title: String?, note: String? = null, rows: @Composable () -> Unit) {
    Column {
        if (title != null) {
            Text(title, color = Palette.muted, fontSize = fit(13.dp), modifier = Modifier.padding(start = 6.dp, bottom = 6.dp))
        }
        Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(Palette.side)) { rows() }
        if (note != null) {
            Text(note, color = Palette.muted, fontSize = fit(12.dp), modifier = Modifier.padding(start = 6.dp, top = 6.dp))
        }
    }
}

/** 하나만 고르는 목록. 고른 줄 오른쪽에 체크 표시 */
@Composable
private fun <T> Choices(items: List<T>, chosen: T, label: (T) -> String, onPick: (T) -> Unit) {
    items.forEachIndexed { i, item ->
        if (i > 0) Divider()
        val on = item == chosen
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 46.dp)
                .clickable { onPick(item) }
                .semantics { selected = on; role = Role.RadioButton }
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                label(item),
                color = Palette.ink,
                fontSize = fit(15.dp),
                fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (on) Check()
        }
    }
}

@Composable
private fun SwitchRow(label: String, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 46.dp)
            .toggleable(value = on, role = Role.Switch, onValueChange = onChange)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, color = Palette.ink, fontSize = fit(15.dp), maxLines = 2, modifier = Modifier.weight(1f))
        Spacer(Modifier.width(12.dp))
        Toggle(on)
    }
}

/** 연결됨 점 색(애플 시스템 초록) */
private val ONLINE = Color(0xFF34C759)

/** 등록된 컴퓨터 한 줄. 지우기는 한 번 더 눌러야 지운다(4초 안에). */
@Composable
private fun ComputerLine(computer: ComputerRow, forget: (String) -> Unit) {
    var asking by remember(computer.id) { mutableStateOf(false) }
    LaunchedEffect(asking) {
        if (asking) {
            delay(4_000)
            asking = false
        }
    }
    // 지금 연결된 컴퓨터는 이름 뒤에 초록 점을 둔다(글로 쓰지 않음).
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 54.dp)
            .semantics { if (computer.connected) stateDescription = "지금 연결됨" }
            .padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
            Text(
                computer.name ?: "이름 모르는 컴퓨터",
                color = Palette.ink,
                fontSize = fit(15.dp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            if (computer.connected) {
                Spacer(Modifier.width(8.dp))
                Box(Modifier.size(8.dp).clip(CircleShape).background(ONLINE))
            }
        }
        Spacer(Modifier.width(12.dp))
        // 컴퓨터 설정 창 정보 칸의 "이 컴퓨터의 키"와 같은 모양. 이름이 같은 컴퓨터를 가른다.
        Text(computer.id.take(16).chunked(4).joinToString(" "), color = Palette.muted, fontSize = fit(12.dp), fontFamily = FontFamily.Monospace, maxLines = 1)
        Spacer(Modifier.width(8.dp))
        Text(
            if (asking) "한 번 더 누르면 지움" else "지우기",
            color = Palette.danger,
            fontSize = fit(14.dp),
            fontWeight = if (asking) FontWeight.SemiBold else FontWeight.Normal,
            modifier = Modifier
                .clip(RoundedCornerShape(10.dp))
                .clickable(role = Role.Button) {
                    if (asking) {
                        asking = false
                        forget(computer.id)
                    } else {
                        asking = true
                    }
                }
                .padding(horizontal = 10.dp, vertical = 8.dp),
        )
    }
}

@Composable
private fun InfoRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth().heightIn(min = 46.dp).padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = Palette.ink, fontSize = fit(15.dp), modifier = Modifier.weight(1f))
        Text(value, color = Palette.muted, fontSize = fit(14.dp), maxLines = 1)
    }
}

@Composable
private fun Divider() {
    Box(Modifier.padding(start = 16.dp).fillMaxWidth().height(1.dp).background(Palette.ink.copy(alpha = 0.08f)))
}

/** 켬/끔 스위치 모양. 누름은 줄 전체가 받는다. */
@Composable
private fun Toggle(on: Boolean) {
    val track = if (on) Palette.accent else Palette.ink.copy(alpha = 0.18f)
    val knob = if (on) Palette.panel else Palette.ink.copy(alpha = 0.7f)
    Box(Modifier.size(width = 46.dp, height = 28.dp).clip(CircleShape).background(track).padding(3.dp)) {
        Box(Modifier.size(22.dp).align(if (on) Alignment.CenterEnd else Alignment.CenterStart).clip(CircleShape).background(knob))
    }
}

@Composable
private fun Check() {
    val ink = Palette.accent
    Canvas(Modifier.size(18.dp)) {
        val path = Path().apply {
            moveTo(size.width * 0.12f, size.height * 0.52f)
            lineTo(size.width * 0.4f, size.height * 0.78f)
            lineTo(size.width * 0.88f, size.height * 0.24f)
        }
        drawPath(path, ink, style = Stroke(size.width * 0.13f, cap = StrokeCap.Round, join = StrokeJoin.Round))
    }
}

/** 왼쪽 위 뒤로 단추. 설정을 닫는다. */
@Composable
private fun Back(onClick: () -> Unit) {
    val ink = Palette.ink
    Box(
        Modifier
            .testTag(SETTINGS_BACK)
            .size(44.dp)
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = "뒤로" },
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.size(20.dp)) {
            val w = size.width
            val h = size.height
            val stroke = w * 0.12f
            drawLine(ink, Offset(w * 0.66f, h * 0.12f), Offset(w * 0.3f, h * 0.5f), stroke, StrokeCap.Round)
            drawLine(ink, Offset(w * 0.3f, h * 0.5f), Offset(w * 0.66f, h * 0.88f), stroke, StrokeCap.Round)
        }
    }
}

@Composable
private fun SideTab(label: String, on: Boolean, onClick: () -> Unit) {
    Text(
        label,
        color = if (on) Palette.ink else Palette.muted,
        fontSize = fit(15.dp),
        fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
        maxLines = 1,
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(if (on) Palette.side else Color.Transparent)
            .clickable(onClick = onClick)
            .semantics { selected = on; role = Role.Tab }
            .padding(horizontal = 14.dp, vertical = 11.dp),
    )
}

@Composable
private fun TopTab(label: String, on: Boolean, onClick: () -> Unit) {
    Text(
        label,
        color = if (on) Palette.ink else Palette.muted,
        fontSize = fit(14.dp),
        fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
        maxLines = 1,
        modifier = Modifier
            .clip(CircleShape)
            .background(if (on) Palette.side else Color.Transparent)
            .clickable(onClick = onClick)
            .semantics { selected = on; role = Role.Tab }
            .padding(horizontal = 14.dp, vertical = 8.dp),
    )
}
