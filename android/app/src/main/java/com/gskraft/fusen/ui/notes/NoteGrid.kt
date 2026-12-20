package com.gskraft.fusen.ui.notes

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridItemSpan
import androidx.compose.foundation.lazy.staggeredgrid.items
import androidx.compose.foundation.lazy.staggeredgrid.rememberLazyStaggeredGridState
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import com.gskraft.fusen.R
import com.gskraft.fusen.ffi.NoteSummary

/** 一覧の見出しつきの区切り */
data class NoteSection(val title: String?, val pinnedIcon: Boolean, val notes: List<NoteSummary>)

/**
 * カードのグリッド（リスト表示では 1 列）。列数は幅で変える（docs/android-spec.md 7.2:
 * 外側の画面 2 列、内側の画面・Tablet 3〜4 列）
 */
@Composable
fun NoteGrid(
    sections: List<NoteSection>,
    badges: Map<String, DeviceBadge>,
    grid: Boolean,
    modifier: Modifier = Modifier,
    contentPadding: PaddingValues = PaddingValues(12.dp),
    selected: Set<String> = emptySet(),
    onClick: ((NoteSummary) -> Unit)? = null,
    onLongClick: ((NoteSummary) -> Unit)? = null,
) {
    BoxWithConstraints(modifier) {
        val columns = when {
            !grid -> 1
            maxWidth < 600.dp -> 2
            maxWidth < 840.dp -> 3
            else -> 4
        }
        val state = rememberLazyStaggeredGridState()
        // 一番上を見ているときに上へ付箋が増えたら（ピン留め・新しい付箋）、一番上に留まる
        if (state.firstVisibleItemIndex == 0 && state.firstVisibleItemScrollOffset == 0) {
            state.requestScrollToItem(0)
        }
        LazyVerticalStaggeredGrid(
            columns = StaggeredGridCells.Fixed(columns),
            state = state,
            contentPadding = contentPadding,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalItemSpacing = 8.dp,
        ) {
            sections.filter { it.notes.isNotEmpty() }.forEach { section ->
                section.title?.let { title ->
                    item(key = "header:$title", span = StaggeredGridItemSpan.FullLine) {
                        SectionHeader(title, section.pinnedIcon)
                    }
                }
                items(section.notes, key = { it.id }) { note ->
                    NoteCard(
                        note,
                        badges,
                        maxLines = if (grid) 8 else 4,
                        selected = note.id in selected,
                        onClick = onClick?.let { { it(note) } },
                        onLongClick = onLongClick?.let { { it(note) } },
                    )
                }
            }
        }
    }
}

@Composable
private fun SectionHeader(title: String, pinned: Boolean) {
    Row(
        Modifier.padding(start = 4.dp, top = 8.dp, bottom = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (pinned) {
            Icon(
                painterResource(R.drawable.ic_push_pin),
                contentDescription = null,
                modifier = Modifier.size(14.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.width(4.dp))
        }
        Text(
            title,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
