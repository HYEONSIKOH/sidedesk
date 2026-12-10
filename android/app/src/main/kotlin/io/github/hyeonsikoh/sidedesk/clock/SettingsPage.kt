package io.github.hyeonsikoh.sidedesk.clock

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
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

const val SETTINGS = "settings"

/** 이보다 넓으면 두 줄로 나눠 놓는다 */
private val TWO_COLUMNS = 460.dp

/**
 * 톱니(또는 시계 길게 누르기)로 여는 설정. 큰 판 전체를 쓴다.
 * 왼쪽(좁으면 위)은 시계 모양, 테마, 진동이고 오른쪽(좁으면 아래)은 화면 켜짐이다.
 */
@Composable
fun SettingsPage(clock: ClockState, actions: PickActions, rest: RestPanel?, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxSize().testTag(SETTINGS).padding(horizontal = 10.dp, vertical = 6.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("설정", color = Palette.ink, fontSize = fit(22.dp), fontWeight = FontWeight.SemiBold, maxLines = 1)
            Spacer(Modifier.width(10.dp))
            Text("SideDesk ${BuildConfig.VERSION_NAME}", color = Palette.muted, fontSize = fit(12.dp), maxLines = 1)
            Spacer(Modifier.weight(1f))
            Text(
                "완료",
                color = Palette.panel,
                fontSize = fit(14.dp),
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                modifier = Modifier
                    .clip(CircleShape)
                    .background(Palette.accent)
                    .clickable(onClick = actions.done)
                    .padding(horizontal = 20.dp, vertical = 9.dp),
            )
        }
        Spacer(Modifier.height(14.dp))
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            if (maxWidth >= TWO_COLUMNS && rest != null) {
                Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(28.dp)) {
                    Look(clock, actions, rest, Modifier.weight(1f).verticalScroll(rememberScrollState()))
                    Display(rest, Modifier.weight(1f).verticalScroll(rememberScrollState()))
                }
            } else {
                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    Look(clock, actions, rest, Modifier)
                    if (rest != null) Display(rest, Modifier)
                }
            }
        }
    }
}

@Composable
private fun Look(clock: ClockState, actions: PickActions, rest: RestPanel?, modifier: Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Item("시계 모양") { Segments(Face.entries, clock.face, Face::label, actions.setFace) }
        Item("테마") { Segments(Theme.entries, clock.theme, { if (it == Theme.Light) "라이트" else "다크" }, actions.setTheme) }
        if (rest != null) {
            Item("진동") { Segments(Vibration.entries, rest.state.vibration, Vibration::label, rest.setVibration) }
            if (!rest.canSetStrength) Text("이 폰은 진동 세기를 바꿀 수 없습니다", color = Palette.muted, fontSize = fit(12.dp))
        }
    }
}

@Composable
private fun Display(rest: RestPanel, modifier: Modifier) {
    val s = rest.state
    Column(modifier, verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Item("화면 켜 두기") { Segments(KeepOn.entries, s.keepOn, KeepOn::label, rest.setKeepOn) }
        Item("자동으로 어둡게") { Segments(RestAfter.entries, s.restAfter, RestAfter::label, rest.setRestAfter) }
        Item("알림이 오면 화면 켜기") { Segments(listOf(true, false), s.wakeOnAlert, { if (it) "켬" else "끔" }, rest.setWakeOnAlert) }
    }
}

@Composable
private fun Item(label: String, control: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, color = Palette.muted, fontSize = fit(13.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
        control()
    }
}

/** 고르는 칸 한 줄. 칸 폭은 글자 수에 맞춰 나눠 긴 이름이 잘리지 않게 하고, 고른 칸만 채운다. */
@Composable
private fun <T> Segments(items: List<T>, chosen: T, label: (T) -> String, onPick: (T) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(CircleShape)
            .background(Palette.side)
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        items.forEach { item ->
            val on = item == chosen
            Text(
                label(item),
                color = if (on) Palette.panel else Palette.ink,
                fontSize = fit(13.dp),
                fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
                textAlign = TextAlign.Center,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .weight(label(item).length.coerceAtLeast(2).toFloat())
                    .clip(CircleShape)
                    .background(if (on) Palette.accent else Color.Transparent)
                    .clickable { onPick(item) }
                    .semantics { selected = on; role = Role.Tab }
                    .padding(vertical = 8.dp, horizontal = 4.dp),
            )
        }
    }
}
