package io.github.hyeonsikoh.sidedesk.home

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hyeonsikoh.sidedesk.ui.Palette
import io.github.hyeonsikoh.sidedesk.ui.glass

/** 연결이 없을 때 시계 화면 위에 띄우는 안내와 '다시 연결' 단추 */
@Composable
fun ConnectionBanner(state: HomeState, onReconnect: () -> Unit, modifier: Modifier = Modifier) {
    AnimatedVisibility(visible = state.offline || state.retrying, modifier = modifier, enter = fadeIn(), exit = fadeOut()) {
        val problem = state.problem
        val title = when {
            state.retrying -> "다시 연결하는 중"
            problem != null -> problem.substringBefore('\n')
            else -> "컴퓨터와 연결되지 않았습니다"
        }
        val detail = when {
            state.retrying -> "케이블과 블루투스로 컴퓨터를 찾고 있습니다"
            else -> problem?.substringAfter('\n', "")?.takeIf { it.isNotBlank() }
                ?: "케이블을 꽂거나, 컴퓨터의 SideDesk 가 켜져 있는지 보세요"
        }
        Row(
            Modifier
                .padding(12.dp)
                .widthIn(max = 640.dp)
                .glass(RoundedCornerShape(22.dp))
                .padding(horizontal = 18.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Column(Modifier.weight(1f, fill = false)) {
                Text(title, color = Palette.ink, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
                Text(detail, color = Palette.ink.copy(alpha = 0.7f), fontSize = 13.sp, modifier = Modifier.padding(top = 2.dp))
            }
            if (state.retrying) {
                CircularProgressIndicator(Modifier.size(22.dp), color = Palette.accent, strokeWidth = 2.5.dp)
                return@Row
            }
            // 등록 안 됨처럼 폰에서 할 일이 없으면 단추를 두지 않는다.
            if (!state.canRetry) return@Row
            Spacer(Modifier.width(4.dp))
            Text(
                "다시 연결",
                color = Palette.panel,
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier
                    .clip(RoundedCornerShape(18.dp))
                    .background(Palette.accent)
                    .clickable(role = Role.Button, onClick = onReconnect)
                    .padding(horizontal = 16.dp, vertical = 10.dp),
            )
        }
    }
}
