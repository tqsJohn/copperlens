//! 所有者：TASK-009（L2 / 层识别；TASK-014 追加 inspect 类变体）
//!
//! 层识别与 inspect 诊断码：code 以 "layer_" 开头，变体只由所有者任务追加。

crate::diag_codes! {
    pub enum LayerCode {
        /// 不同优先级的来源不一致：采用最高优先级来源的结论，列出全部来源。
        ///
        /// 例外（板框回退，见 `copperlens_engine::identify::identify_layers_with_job`）：采用的是
        /// 优先级最低的推断 Profile（文件名回退声明），chosen 为 null，candidates[0] 为该推断；
        /// resolve_with 同时给出确认（Profile:NP）与拒绝（Other）。由几何推断的 GM<n>（见
        /// `copperlens_engine::outline_infer`）相同，只是采用的声明来自 geometry_evidence；由几何证明的
        /// DesignSpark Board Outline 文件也相同，message 另写明没有检查的铜层。
        ///
        /// Allegro 文件头不能确定角色，而能读出的内容与文件名不矛盾时采用文件名：chosen 同样为 null，message
        /// 说明文件头不能确定角色的原因。
        RoleConflict => ("layer_role_conflict", Warning, ["layer_role"]),
        /// 同一优先级的来源不一致：层角色被阻断，铜层数因此也未知。
        RoleAmbiguous => ("layer_role_ambiguous", Ambiguous, ["layer_role"]),
        /// 没有任何来源能识别层角色。文件头表明是 Allegro 或 PADS 而不能确定角色时，message 说明原因，
        /// span 指向相关注释；Allegro 文件头写明的内容与文件名矛盾时不采用文件名，同样如此。
        RoleUnknown => ("layer_role_unknown", Warning, ["layer_role"]),
        /// `.FileFunction`、gbrjob FileFunction 或 layer_role 覆盖值不合法。
        FileFunctionInvalid => ("layer_file_function_invalid", Warning, ["layer_role"]),
        /// 铜层叠层顺序无法确定：内层缺序号、铜层位置重复、序号与位置不符、缺少顶层或底层，或输入中还有可能是
        /// 铜层而没有识别出的文件。
        StackupOrderUnknown => ("layer_stackup_order_unknown", Warning, ["layer_role"]),
        /// gbrjob 声明的铜层数与识别出的铜层数不一致。
        JobLayerCountMismatch => ("layer_job_layer_count_mismatch", Warning, []),
        /// 多个文件的层功能相同（PITFALLS Z3）。
        RoleDuplicate => ("layer_role_duplicate", Warning, ["layer_role"]),
        /// 没有 Profile 层，gbrjob 也没有声明 Size：板框未知。板框与其他内容画在同一张 Allegro 底片上时，
        /// message 说明该底片，resolve_with 不建议把它声明为板框。
        OutlineMissing => ("layer_outline_missing", Degraded, ["layer_role"]),
        /// Allegro 铜层底片的文件头写明还有板框、图框等内容：它们计入铜的测量值。
        CopperFilmMixed => ("layer_copper_film_mixed", Warning, []),
        /// 多个层被识别为 Profile：板框有歧义。
        OutlineMultiple => ("layer_outline_multiple", Ambiguous, ["layer_role"]),
        /// 没有角色已知为铜的层：铜层数未知（不是 0），也没有可测量的铜层。
        CopperMissing => ("layer_copper_missing", Degraded, ["layer_role"]),
        /// Profile 层的线段端点存在奇数度点：板框没有闭合。
        OutlineOpen => ("layer_outline_open", Warning, []),
        /// 输入中有多个 job 文件：只采用 path 字节序最前者。
        JobMultiple => ("layer_job_multiple", Warning, []),
        /// 输出中疑似个人信息的值被替换为 `"<redacted>"`。
        PiiRedacted => ("layer_pii_redacted", Info, []),
    }
}
