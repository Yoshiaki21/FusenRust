package com.gskraft.fusen

import android.app.Application
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import com.gskraft.fusen.data.FusenRepository
import com.gskraft.fusen.data.SettingsStore
import com.gskraft.fusen.sync.SyncWorker

/** アプリ全体で 1 つの状態（Rust の FusenCore と設定）を持つ */
class FusenApplication : Application() {
    lateinit var settings: SettingsStore
        private set
    lateinit var repository: FusenRepository
        private set

    override fun onCreate() {
        super.onCreate()
        settings = SettingsStore(this)
        repository = FusenRepository(this, settings)
        // 前面にある間だけ WebSocket で同期する（docs/android-spec.md 8 章）
        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = repository.onForeground()
            override fun onStop(owner: LifecycleOwner) = repository.onBackground()
        })
        // バックグラウンドでは WorkManager で 15 分ごとに 1 回同期する
        SyncWorker.schedule(this)
    }
}
