import 'package:design_system_module/design_system_module.dart';
import 'package:flutter/material.dart';

import '../../domain/model/sugestao_escrita.dart';
import '../controllers/sugestao_escrita_controller.dart';

/// Plano 46 — liga e desliga a sugestão, ao lado das abas do compositor.
///
/// Só existe quando a empresa libera o recurso; quem decide mostrar é a tela.
class ControleDeSugestao extends StatelessWidget {
  final SugestaoEscritaEstado estado;
  final void Function({required bool ligada, required bool todas}) aoDefinir;

  const ControleDeSugestao({
    super.key,
    required this.estado,
    required this.aoDefinir,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final ligada = estado.ligada;
    final cor = ligada ? colors.accentHover : colors.fgMuted;
    // Já vale para todas: oferecer de novo a mesma escolha não faria nada.
    final valeParaTodas =
        estado.preferencia?.origem == OrigemDaPreferencia.usuario;
    // Abrir o menu não conta como sair do campo de texto.
    return TextFieldTapRegion(
      child: PopupMenuButton<({bool ligada, bool todas})>(
        tooltip: ligada ? 'Sugestões ligadas' : 'Sugestões desligadas',
        onSelected: (e) => aoDefinir(ligada: e.ligada, todas: e.todas),
        itemBuilder: (_) => [
          CheckedPopupMenuItem(
            value: (ligada: !ligada, todas: false),
            checked: ligada,
            child: const Text('Nesta conversa'),
          ),
          const PopupMenuDivider(),
          if (!(valeParaTodas && ligada))
            const PopupMenuItem(
              value: (ligada: true, todas: true),
              child: Text('Ligar em todas as minhas conversas'),
            ),
          if (!(valeParaTodas && !ligada))
            const PopupMenuItem(
              value: (ligada: false, todas: true),
              child: Text('Desligar em todas as minhas conversas'),
            ),
        ],
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 6),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (estado.fase == FaseDaSugestao.pedindo)
                SizedBox.square(
                  dimension: 11,
                  child: CircularProgressIndicator(
                    strokeWidth: 1.5,
                    color: cor,
                  ),
                )
              else
                Icon(
                  ligada ? Icons.auto_awesome : Icons.auto_awesome_outlined,
                  size: 13,
                  color: cor,
                ),
              const SizedBox(width: 5),
              Flexible(
                child: Text(
                  'Sugestões',
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(fontSize: 11.5, color: cor),
                ),
              ),
              Icon(Icons.arrow_drop_down, size: 16, color: cor),
            ],
          ),
        ),
      ),
    );
  }
}
