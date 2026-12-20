package com.gskraft.fusen.sync

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.gskraft.fusen.FusenApplication
import java.util.concurrent.TimeUnit

/**
 * バックグラウンドの定期同期（15 分ごと・ネットワークがあるとき）。1 回同期して終わる。常駐はしない
 * （docs/android-spec.md 8 章）。前面にある間は WebSocket で同期しているので何もしない
 */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val app = applicationContext as FusenApplication
        return if (app.repository.syncInBackground()) Result.success() else Result.retry()
    }

    companion object {
        private const val NAME = "fusen-periodic-sync"

        /** 定期同期を登録する（登録済みなら何もしない） */
        fun schedule(context: Context) {
            val request = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .build()
            WorkManager.getInstance(context)
                .enqueueUniquePeriodicWork(NAME, ExistingPeriodicWorkPolicy.KEEP, request)
        }
    }
}
