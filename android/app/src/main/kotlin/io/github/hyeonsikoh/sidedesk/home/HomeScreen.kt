package io.github.hyeonsikoh.sidedesk.home

import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import io.github.hyeonsikoh.sidedesk.ui.GlassPress
import io.github.hyeonsikoh.sidedesk.ui.Palette
import io.github.hyeonsikoh.sidedesk.ui.GroundSpot
import io.github.hyeonsikoh.sidedesk.ui.LocalGround
import io.github.hyeonsikoh.sidedesk.ui.glass
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import io.github.hyeonsikoh.sidedesk.ui.glassGround
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.hyeonsikoh.sidedesk.R

@Composable
fun HomeScreen(state: HomeState, onAnswer: (Boolean) -> Unit) {
    val p = Palette
    val colors = if (p.dark) {
        darkColorScheme(primary = p.accent, onPrimary = p.panel, surface = p.ground, onSurface = p.ink)
    } else {
        lightColorScheme(primary = p.accent, onPrimary = p.panel, surface = p.ground, onSurface = p.ink)
    }
    MaterialTheme(colorScheme = colors) {
        CompositionLocalProvider(LocalGround provides remember { GroundSpot() }, LocalIndication provides GlassPress) {
        // 바탕이 투명이면 글자색 기본값이 검정이 되므로 테마 글자색을 직접 준다.
        Surface(Modifier.fillMaxSize().glassGround(), color = Color.Transparent, contentColor = p.ink) {
            // 카메라 구멍과 시스템 막대를 피한다.
            Box(Modifier.safeDrawingPadding().padding(24.dp), contentAlignment = Alignment.Center) {
            Box(Modifier.glass(RoundedCornerShape(28.dp)).padding(28.dp), contentAlignment = Alignment.Center) {
                val code = state.pairingCode
                if (code != null) {
                    Pairing(code, onAnswer)
                } else {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        // 안내가 두 줄이면 첫 줄은 제목, 나머지는 설명으로 작게. 낱말 중간에서 줄을 바꾸지 않는다.
                        val text = state.problem ?: state.computerName ?: stringResource(R.string.home_waiting)
                        val title = text.substringBefore('\n')
                        val detail = text.substringAfter('\n', "").takeIf { it.isNotBlank() }
                        Text(
                            text = title,
                            style = MaterialTheme.typography.headlineMedium.copy(lineBreak = LineBreak.Heading),
                            textAlign = TextAlign.Center,
                            modifier = Modifier.alpha(if (state.dimmed) 0.4f else 1f),
                        )
                        detail?.let {
                            Text(
                                text = it,
                                style = MaterialTheme.typography.bodyLarge.copy(lineBreak = LineBreak.Paragraph),
                                textAlign = TextAlign.Center,
                                modifier = Modifier.padding(top = 12.dp).alpha(0.7f),
                            )
                        }
                        if (state.dimmed) {
                            Text(
                                text = stringResource(R.string.home_lost),
                                style = MaterialTheme.typography.bodyMedium,
                                modifier = Modifier.padding(top = 8.dp),
                            )
                        }
                        state.notice?.let {
                            Text(
                                text = it,
                                style = MaterialTheme.typography.bodySmall,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.padding(top = 16.dp).alpha(0.6f),
                            )
                        }
                    }
                }
            }
            }
        }
        }
    }
}

@Composable
private fun Pairing(code: String, onAnswer: (Boolean) -> Unit) {
    // 폰에서 맞다고 한 뒤에는 컴퓨터 쪽 답을 기다린다. 새 번호가 오면 처음부터.
    var answered by remember(code) { mutableStateOf(false) }
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(stringResource(R.string.pairing_question), style = MaterialTheme.typography.titleMedium)
        Text(code.chunked(3).joinToString(" "), style = MaterialTheme.typography.displayMedium)
        if (answered) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.5.dp)
                Text(
                    "컴퓨터에서도 같은 번호인지 보고 등록을 눌러 주세요",
                    style = MaterialTheme.typography.bodyLarge.copy(lineBreak = LineBreak.Paragraph),
                    textAlign = TextAlign.Center,
                )
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                OutlinedButton(onClick = { onAnswer(false) }) { Text(stringResource(R.string.pairing_no)) }
                Button(onClick = {
                    answered = true
                    onAnswer(true)
                }) { Text(stringResource(R.string.pairing_yes)) }
            }
        }
    }
}
